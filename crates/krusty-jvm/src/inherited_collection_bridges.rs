//! JVM bridge plans for collection members inherited from a library superclass, Java or Kotlin.
//!
//! Declaration shape comes from `.kotlin_builtins`, Java substitution comes from classfile generic
//! signatures, and the small non-derivable type-safe-barrier policy is keyed by the complete builtin
//! declaration identity. The resulting plans remain backend facts; common IR never carries owners,
//! descriptors, classfile signatures, or runtime type checks.

use krusty::fx_hash::{HashMap, HashSet};
use std::collections::VecDeque;
use std::sync::Arc;

use krusty::ir::{IrAppliedClassifier, IrClass, IrFile};
use krusty::jvm::classpath::mapped_builtin_realizations::DecodedBuiltinMember;
use krusty::jvm::classpath::Classpath;
use krusty::jvm::classreader::{ClassInfo, MethodSig};
use krusty::jvm::mapped_builtin_declarations::{
    CollectionBridgeFailure, CollectionBridgePolicy, MappedBuiltinMemberKind,
};
use krusty::jvm::method_descriptors::{jvm_declared_ty, jvm_tys};
use krusty::jvm::names::{method_descriptor, owned_classfile_internal_name};
use krusty::names::property_getter_name;
use krusty::types::{ty_subst, ty_subst_all, Ty, TyKind, TypeName};

mod superclass_finals;
pub(super) use superclass_finals::source_superclass_finals;

#[derive(Default)]
pub(super) struct InheritedCollectionBridges {
    by_class: HashMap<TypeName, Vec<InheritedCollectionBridge>>,
    replaced_ordinary: HashSet<(TypeName, String, String)>,
    before_ordinary: HashMap<(TypeName, String, String), Vec<InheritedCollectionBridge>>,
}

impl InheritedCollectionBridges {
    pub(super) fn for_class(&self, class: TypeName) -> &[InheritedCollectionBridge] {
        self.by_class.get(&class).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The inherited bridges kotlinc writes immediately before the ordinary bridge `name`
    /// `descriptor`, which belongs to the same fake override.
    pub(super) fn before_ordinary(
        &self,
        class: TypeName,
        name: &str,
        descriptor: &str,
    ) -> &[InheritedCollectionBridge] {
        self.before_ordinary
            .get(&(class, name.to_string(), descriptor.to_string()))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub(super) fn replaces_ordinary(&self, class: TypeName, name: &str, descriptor: &str) -> bool {
        self.replaced_ordinary
            .contains(&(class, name.to_string(), descriptor.to_string()))
    }
}

#[derive(Clone, Debug)]
pub(super) struct InheritedCollectionBridge {
    pub(super) name: String,
    pub(super) parameters: Vec<Ty>,
    pub(super) parameter_names: Vec<String>,
    pub(super) result: Ty,
    pub(super) body: InheritedCollectionBridgeBody,
}

#[derive(Clone, Debug)]
pub(super) enum InheritedCollectionBridgeBody {
    /// `ACC_PUBLIC|ACC_ABSTRACT`: the superclass leaves the member abstract (`AbstractList.size()`),
    /// so its specialization stays abstract (`abstract int getSize()`) for a subclass to implement.
    Abstract {
        signature: Option<InheritedBridgeSignature>,
    },
    /// `ACC_PUBLIC|ACC_BRIDGE`: call the immediate superclass implementation.
    SuperDelegate {
        owner: TypeName,
        name: String,
        descriptor: String,
        delegate_result: Ty,
        /// Per entry parameter, the value class its carrier slot is boxed back into for the
        /// superclass's erased slot (`Key.box-impl`).
        boxed_parameters: Vec<Option<TypeName>>,
        /// The value class whose carrier the specialization returns, boxed in the superclass's
        /// erased result (`Key.unbox-impl`).
        boxed_result: Option<TypeName>,
        signature: Option<InheritedBridgeSignature>,
    },
    /// A bridge that delegates to another entry on the generated class.
    Checked {
        access: InheritedCollectionBridgeAccess,
        checks: Vec<InheritedCollectionCheck>,
        failure: Option<CollectionBridgeFailure>,
        delegate_name: String,
        delegate_descriptor: String,
        delegate_result: Ty,
        /// The value class whose carrier the delegate returns when this bridge's own result is
        /// the erased reference (`Key.box-impl`).
        boxed_result: Option<TypeName>,
        cast_arguments: Vec<InheritedCollectionCheck>,
        signature: Option<InheritedBridgeSignature>,
    },
}

/// The semantic parameter and result types a bridge's generic `Signature` is written from. The
/// backend's signature formatter spells them, projections and declaration-site wildcards included.
#[derive(Clone, Debug)]
pub(super) struct InheritedBridgeSignature {
    pub(super) parameters: Vec<Ty>,
    pub(super) result: Ty,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum InheritedCollectionBridgeAccess {
    Final,
    FinalSynthetic,
    Synthetic,
}

#[derive(Clone, Debug)]
pub(super) struct InheritedCollectionCheck {
    pub(super) parameter: u16,
    pub(super) class_name: String,
    /// The declared type, which decides whether kotlinc asks `TypeIntrinsics` instead.
    pub(super) tested: Ty,
    pub(super) nullable: bool,
    /// A null argument jumps past the type test, instead of joining it as `null || is T`
    /// ([`Quirk::BoxedIntRemoveBridgeJoinsNullTest`] has the joined form).
    ///
    /// [`Quirk::BoxedIntRemoveBridgeJoinsNullTest`]: krusty::kotlin_version::Quirk::BoxedIntRemoveBridgeJoinsNullTest
    pub(super) jumps_past_type_test: bool,
    /// The checked reference is a value class's box and the delegate takes its carrier
    /// (`unbox-impl`).
    pub(super) unbox: bool,
}

/// Select every inherited-collection bridge after ordinary override bridges are known. This is a
/// read-only JVM representation pass over common IR.
pub(super) fn select(
    ir: &IrFile,
    classpath: &Classpath,
    override_results: &crate::override_results::OverrideResults,
    abstract_overrides: &crate::abstract_builtin_overrides::AbstractBuiltinOverrides,
) -> Result<InheritedCollectionBridges, crate::backend::SkipReason> {
    let mut result = InheritedCollectionBridges::default();
    // A class reads what its source superclasses were already given, so they are planned first.
    let mut order: Vec<usize> = (0..ir.classes.len()).collect();
    order.sort_by_key(|&index| source_superclass_depth(ir, &ir.classes[index]));
    for class_index in order {
        if !crate::override_results::realizes_overrides(ir, class_index) {
            continue;
        }
        let selection = synthesize(
            ir,
            class_index,
            classpath,
            override_results,
            abstract_overrides,
            &result,
        )?;
        let class = ir.classes[class_index].fq_name_id();
        result.replaced_ordinary.extend(
            selection
                .replaced_ordinary
                .into_iter()
                .map(|(name, descriptor)| (class, name, descriptor)),
        );
        for ((name, descriptor), bridge) in selection.before_ordinary {
            result
                .before_ordinary
                .entry((class, name, descriptor))
                .or_default()
                .push(bridge);
        }
        if !selection.bridges.is_empty() {
            result.by_class.insert(class, selection.bridges);
        }
    }
    Ok(result)
}

#[derive(Default)]
struct BridgeSelection {
    bridges: Vec<InheritedCollectionBridge>,
    replaced_ordinary: Vec<(String, String)>,
    /// Bridges that precede the ordinary bridge `(name, descriptor)` instead of following all of
    /// them.
    before_ordinary: Vec<((String, String), InheritedCollectionBridge)>,
}

struct ReplacedPropertyBridge {
    name: String,
    parameters: Vec<Ty>,
    result: Ty,
    descriptor: String,
}

fn synthesize(
    ir: &IrFile,
    class_index: usize,
    classpath: &Classpath,
    override_results: &crate::override_results::OverrideResults,
    abstract_overrides: &crate::abstract_builtin_overrides::AbstractBuiltinOverrides,
    planned: &InheritedCollectionBridges,
) -> Result<BridgeSelection, crate::backend::SkipReason> {
    let class = &ir.classes[class_index];
    if class.is_interface || class.is_annotation {
        return Ok(BridgeSelection::default());
    }
    // The superclass chain starts with the superclasses this session compiles, which publish what
    // their IR declares, and continues into the dependency classes the classpath reads.
    let sources = source_superclasses(ir, class)?;
    let dependency_start = sources
        .last()
        .map_or(class.superclass, |last| last.class.superclass);
    if sources.is_empty() && classpath.find_name(class.superclass).is_none() {
        return Ok(BridgeSelection::default());
    }
    // kotlinc's `BridgeLowering` gives a fake override of a special builtin member its pair of
    // bridges whatever language the superclass is written in: a Kotlin superclass's member is only
    // skipped where that class already publishes a final bridge under the special signature
    // (`kotlin.collections.AbstractSet<E>.contains(Object)` is an ordinary method, so a subclass
    // over `String` still gets `contains(String)` and the final `contains(Object)`).
    if class.superclass == krusty::types::wk::java_object() {
        return Ok(BridgeSelection::default());
    }

    let Some(start) = direct_supertype(class) else {
        return Ok(BridgeSelection::default());
    };
    let dependency_applied = applied_superclass(ir, class, dependency_start);
    let dependency_known = dependency_start != krusty::types::wk::java_object()
        && classpath.find_name(dependency_start).is_some();
    // A Java superclass's members are the mutable face's Java methods, their type-parameter slots
    // references. A Kotlin superclass's are fake overrides mapped like any Kotlin declaration: a
    // substituted `Int` parameter is `int`, and only a result a type parameter declares is boxed
    // (kotlinc's `forceBoxedReturnType`).
    // A source superclass's members are mapped like any Kotlin declaration; a dependency
    // superclass's follow the class they are read from.
    let dependency_slots = if classpath
        .find_name(dependency_start)
        .is_some_and(|info| info.meta.class_kind.is_some())
    {
        SlotMapping::Kotlin
    } else {
        SlotMapping::JavaReferences
    };
    let mut source_faces = Vec::new();
    for node in &sources {
        source_faces.extend(source_builtin_faces(ir, classpath, node));
    }
    let mut dependency_faces = Vec::new();
    if dependency_known {
        let applied = match dependency_applied {
            Some(applied) => applied,
            // With no source superclass the dependency superclass is the direct one.
            None if sources.is_empty() => start,
            None => {
                return Err(crate::backend::SkipReason::InheritedCollectionBridges(
                    format!(
                        "missing checked applied superclass {}",
                        dependency_start.render()
                    ),
                ));
            }
        };
        dependency_faces.extend(applied_builtin_faces(classpath, applied));
    } else if sources.is_empty() {
        dependency_faces.extend(applied_builtin_faces(classpath, start));
    }
    let source_specifications = bridge_members_of(
        classpath,
        source_faces,
        SlotMapping::Kotlin,
        jdk_members_are_java(ir),
    );
    let dependency_specifications = bridge_members_of(
        classpath,
        dependency_faces,
        dependency_slots,
        jdk_members_are_java(ir),
    );
    if source_specifications.is_empty() && dependency_specifications.is_empty() {
        return Ok(BridgeSelection::default());
    }

    let mut found = Vec::new();
    let mut seen = HashSet::default();
    let mut found_members = HashSet::default();
    // A class over a source superclass with no type parameters has the superclass's own fake
    // overrides, whose bridges that superclass already wrote; only a generic superclass's members
    // are specialized by the subclass's type arguments.
    let source_members_specialize = sources
        .first()
        .is_some_and(|nearest| !nearest.bindings.is_empty());
    for node in &sources {
        // A superclass's member implements a builtin member only where that superclass itself has
        // the builtin in its hierarchy: `GenericBase.contains(T)` is no `Collection.contains` of the
        // `Collection` face a subclass introduces over it.
        let node_specifications = bridge_members_of(
            classpath,
            source_builtin_faces(ir, classpath, node),
            SlotMapping::Kotlin,
            jdk_members_are_java(ir),
        );
        for (specification, method) in
            source_members(ir, override_results, node, &node_specifications)?
        {
            let key = (method.name.clone(), method.descriptor.clone());
            if !seen.insert(key) {
                continue;
            }
            if !found_members.insert((
                specification.source_name.clone(),
                specification.descriptor.clone(),
                specification.kind,
            )) {
                continue;
            }
            if !source_members_specialize {
                continue;
            }
            found.push(FoundMember {
                specification: specification.clone(),
                method,
                class_bindings: node.bindings.clone(),
                declared_parameter_names: None,
                preceding_parameter_names: None,
                from_preceding_interface: false,
                restated_result: None,
                kotlin_declared: true,
                interface_default: false,
                slots: SlotMapping::Kotlin,
                stated_rigidly: false,
            });
        }
    }
    // The members a source superclass declares keep that class's place ahead of the dependency chain.
    let source_found = found.len();
    let chain = match (dependency_known, dependency_applied) {
        (true, Some(applied)) => java_superclass_chain(classpath, applied),
        (true, None) if sources.is_empty() => java_superclass_chain(classpath, start),
        _ => Vec::new(),
    };
    // After the superclass chain, the interface defaults it inherits without redeclaring
    // (`java.util.Map.getOrDefault` under `kotlin.collections.AbstractMap`).
    // An abstract class leaves the defaults of its source superclasses' interfaces as they are;
    // only a concrete class's fake override of one is specialized.
    let source_defaults = if class.is_abstract || !source_members_specialize {
        Vec::new()
    } else {
        interface_chain(
            classpath,
            sources.iter().flat_map(source_interface_seeds).collect(),
        )
    };
    let dependency_defaults = interface_chain(classpath, dependency_interface_seeds(&chain));
    // kotlinc lists a member where its Kotlin name first appears among the callable names of the
    // chain: each class's fields before its methods, the class itself before its superclasses. A
    // renamed Java member (`keySet` for the property `keys`) is reached where its Kotlin name enters
    // the scope instead, after the names the Java classes declare.
    let mut callable_names: Vec<&str> = Vec::new();
    let origins = chain
        .iter()
        .map(|node| (node, false, &dependency_specifications, dependency_slots))
        .chain(
            source_defaults
                .iter()
                .map(|node| (node, true, &source_specifications, SlotMapping::Kotlin)),
        )
        .chain(
            dependency_defaults
                .iter()
                .map(|node| (node, true, &dependency_specifications, dependency_slots)),
        );
    for (node, interface, specifications, slots) in origins {
        callable_names.extend(node.info.fields.iter().map(|field| field.name.as_str()));
        callable_names.extend(
            node.info
                .methods
                .iter()
                .filter(|method| is_instance_api(method))
                .map(|method| method.name.as_str()),
        );
        for method in &node.info.methods {
            if !is_instance_api(method) || (interface && method.is_abstract()) {
                continue;
            }
            let key = (method.name.clone(), method.descriptor.clone());
            if !seen.insert(key) {
                continue;
            }
            // A Kotlin class declares a renamed member under its Kotlin JVM name (`removeAt`,
            // `getSize`); its physical-name method is the final special bridge to it.
            let kotlin_node = node.info.meta.class_kind.is_some();
            let Some(specification) = specifications.iter().find(|specification| {
                let name = if kotlin_node {
                    specification.kotlin_jvm_name()
                } else {
                    specification.physical_name.clone()
                };
                name == method.name && specification.descriptor == method.descriptor
            }) else {
                continue;
            };
            if !found_members.insert((
                specification.source_name.clone(),
                specification.descriptor.clone(),
                specification.kind,
            )) {
                continue;
            }
            // A Java superclass that does not purely implement the collection states its members
            // over platform type variables, whose positions accept null. The builtin's non-null
            // slots apply to a Kotlin declaration, a pure implementation's rigid variables, and a
            // Java class a Kotlin superclass extends (that class's own fake overrides state them).
            // An interface default arrives through the nearest class that implements the interface,
            // and a mapped JDK member no class declares keeps its platform types.
            let mut specification = specification.clone();
            let mut stated_rigidly = false;
            if slots == SlotMapping::JavaReferences && !kotlin_node {
                let rigid = states_members_rigidly(classpath, &chain, node, interface);
                // Only a subclass's pure edge restates a member over the builtin's declaration; a
                // pure class declaring the member itself keeps the Java parameter's `p0`.
                stated_rigidly = rigid
                    && !interface
                    && chain
                        .iter()
                        .take_while(|class| class.info.this_class != node.info.this_class)
                        .any(|class| {
                            krusty::jvm::jvm_libraries::purely_implements_mapped_collection(
                                &class.info,
                            )
                        });
                if !rigid {
                    specification.parameter_accepts_null.fill(true);
                } else if !interface {
                    specification.parameter_accepts_null =
                        specification.declared_accepts_null.clone();
                } else if !specification.mapped_jdk_member {
                    // The builtin's own member over the pure implementation's rigid type
                    // arguments: a substituted `Int` is the primitive slot.
                    specification.parameters = specification.kotlin_parameters.clone();
                    specification.slots = SlotMapping::Kotlin;
                }
            }
            found.push(FoundMember {
                specification,
                method: InheritedMethod {
                    name: method.name.clone(),
                    descriptor: method.descriptor.clone(),
                    is_abstract: method.is_abstract(),
                    substitution: MethodSubstitution::Classfile(method.signature.clone()),
                },
                class_bindings: node.bindings.clone(),
                declared_parameter_names: declared_parameter_names(classpath, &node.info, method),
                preceding_parameter_names: None,
                from_preceding_interface: false,
                restated_result: None,
                kotlin_declared: kotlin_node,
                interface_default: interface,
                slots,
                stated_rigidly: stated_rigidly && !interface,
            });
        }
    }

    found[source_found..].sort_by_key(|member| {
        callable_names
            .iter()
            .position(|name| *name == member.specification.source_name)
            .unwrap_or(usize::MAX)
    });

    // kotlinc emits the bridges in the order of the class's fake overrides. A member a Kotlin
    // superclass declares keeps that class's place in the chain; the members of its Java
    // superclasses follow the Kotlin scope of the collection face, the mutable interface's own
    // members before the read-only ones it inherits, not the order the Java class file lists them
    // (`remove` precedes `contains`, although `AbstractCollection` declares them the other way
    // round).
    // A Java superclass's own fake overrides keep its class-file order.
    found.sort_by_key(|member| {
        if member.kotlin_declared || member.slots == SlotMapping::JavaReferences {
            return 0;
        }
        1 + source_specifications
            .iter()
            .chain(&dependency_specifications)
            .position(|specification| {
                specification.source_name == member.specification.source_name
                    && specification.descriptor == member.specification.descriptor
                    && specification.kind == member.specification.kind
            })
            .unwrap_or(source_specifications.len() + dependency_specifications.len())
    });

    let preceding = members_of_interfaces(
        ir,
        classpath,
        class,
        class.interfaces_before_superclass as usize,
    );
    // A listed interface restates a member of a Java direct superclass with the Kotlin
    // declaration, except that a JDK collection which purely implements it (`java.util.ArrayList`)
    // wins over an interface listed after it. The class that extends the Java one decides: a
    // subclass of it in this module inherits that choice.
    let restating = sources.last().map_or(class, |last| last.class);
    let listed = members_of_interfaces(ir, classpath, restating, usize::MAX);
    let listed_before = restating.interfaces_before_superclass as usize;
    let restated_before = members_of_interfaces(ir, classpath, restating, listed_before);
    let java_superclass = chain
        .first()
        .filter(|node| node.info.meta.class_kind.is_none());
    let later_interfaces_restate = java_superclass
        .is_some_and(|node| !krusty::jvm::jvm_libraries::is_pure_jdk_collection(&node.info));
    for member in &mut found {
        let declares = |entry: &&ListedInterfaceMember| {
            entry.physical_name == member.method.name
                && entry.descriptor == member.method.descriptor
        };
        if let Some(matched) = preceding.iter().find(declares) {
            member.preceding_parameter_names = matched.parameter_names.clone();
            member.from_preceding_interface = true;
            if !matched.from_java_interface
                && !member.kotlin_declared
                && member.specification.slots == SlotMapping::JavaReferences
            {
                member.specification.parameters = member.specification.kotlin_parameters.clone();
                member.specification.parameter_accepts_null =
                    member.specification.declared_accepts_null.clone();
                member.specification.slots = SlotMapping::Kotlin;
            }
        }
        let restated = java_superclass.is_some()
            && (later_interfaces_restate || restated_before.iter().any(|entry| declares(&entry)));
        member.restated_result = listed
            .iter()
            .find(declares)
            .filter(|_| restated)
            .map(|entry| entry.generic_result);
    }
    found.sort_by_key(|member| {
        preceding
            .iter()
            .position(|entry| {
                entry.physical_name == member.method.name
                    && entry.descriptor == member.method.descriptor
            })
            .unwrap_or(usize::MAX)
    });

    let facts = SuperclassFacts {
        override_results,
        abstract_overrides,
        planned,
        sources: &sources,
    };
    let mut selection = BridgeSelection::default();
    for member in order_members(found) {
        let member = member_bridges(ir, class, classpath, &facts, member);
        selection.bridges.extend(member.bridges);
        selection.replaced_ordinary.extend(member.replaced_ordinary);
        selection.before_ordinary.extend(member.before_ordinary);
    }
    Ok(selection)
}

/// A superclass of a class compiled in this session: its declarations, and its type parameters bound
/// to the arguments the subclass's checked hierarchy applies to it.
struct SourceSuperclass<'a> {
    class: &'a IrClass,
    bindings: HashMap<String, Ty>,
}

/// The type `owner` has in the checked supertype hierarchy of `class`.
/// The builtin members each face of `faces` declares, the first of each JVM name and descriptor.
fn bridge_members_of(
    classpath: &Classpath,
    faces: Vec<Ty>,
    slots: SlotMapping,
    jdk_members_are_java: bool,
) -> Vec<BridgeMember> {
    let mut specifications = Vec::<BridgeMember>::new();
    for face in faces {
        for member in builtin_bridge_members(classpath, face, slots, jdk_members_are_java) {
            if !specifications.iter().any(|known| {
                known.physical_name == member.physical_name && known.descriptor == member.descriptor
            }) {
                specifications.push(member);
            }
        }
    }
    specifications
}

fn applied_superclass(ir: &IrFile, class: &IrClass, owner: TypeName) -> Option<Ty> {
    ir.classifier_hierarchies
        .get(&class.fq_name_id())?
        .iter()
        .find(|entry| entry.classifier == owner)
        .map(|entry| entry.applied)
}

/// The superclasses of `class` this session compiles, nearest first, up to the first one it does
/// not.
fn source_superclasses<'a>(
    ir: &'a IrFile,
    class: &IrClass,
) -> Result<Vec<SourceSuperclass<'a>>, crate::backend::SkipReason> {
    let missing = |detail: String| crate::backend::SkipReason::InheritedCollectionBridges(detail);
    let mut chain = Vec::new();
    let mut current = class.superclass;
    let mut seen = HashSet::default();
    while seen.insert(current) {
        let Some(source) = ir
            .classes
            .iter()
            .find(|candidate| candidate.fq_name_id() == current)
        else {
            break;
        };
        let mut formals = match ir.class_signature_name(current) {
            Some(signature) => signature
                .type_params
                .iter()
                .map(|parameter| parameter.semantic_name.clone())
                .collect::<Vec<_>>(),
            None if source.type_params.is_empty() => Vec::new(),
            None => {
                return Err(missing(format!(
                    "missing checked generic superclass declaration {}",
                    current.render()
                )));
            }
        };
        formals.extend(source.captured_type_params.iter().cloned());
        // A superclass that declares no type parameter is applied to nothing, so its subclass
        // records no application of it (an enum entry's body class over its enum).
        let arguments = if formals.is_empty() {
            Vec::new()
        } else {
            let applied = applied_superclass(ir, class, current).ok_or_else(|| {
                missing(format!(
                    "missing checked applied superclass {}",
                    current.render()
                ))
            })?;
            applied.non_null().type_args().to_vec()
        };
        if formals.len() != arguments.len() {
            return Err(missing(format!(
                "superclass {} declares {} type parameters but its checked application has {} arguments",
                current.render(),
                formals.len(),
                arguments.len()
            )));
        }
        chain.push(SourceSuperclass {
            class: source,
            bindings: formals.into_iter().zip(arguments).collect(),
        });
        current = source.superclass;
    }
    Ok(chain)
}

/// How many superclasses of `class` this session compiles.
fn source_superclass_depth(ir: &IrFile, class: &IrClass) -> usize {
    let mut depth = 0;
    let mut current = class.superclass;
    let mut seen = HashSet::default();
    while seen.insert(current) {
        let Some(source) = ir
            .classes
            .iter()
            .find(|candidate| candidate.fq_name_id() == current)
        else {
            break;
        };
        depth += 1;
        current = source.superclass;
    }
    depth
}

/// The mapped builtin faces a source superclass implements, at the arguments its subclass applies
/// to it, nearest first.
fn source_builtin_faces(
    ir: &IrFile,
    classpath: &Classpath,
    superclass: &SourceSuperclass<'_>,
) -> Vec<Ty> {
    builtin_faces_of(classpath, hierarchy_of(ir, superclass.class.fq_name_id()))
        .into_iter()
        .map(|face| ty_subst(face, &superclass.bindings))
        .collect()
}

/// The classifiers of a checked `hierarchy` the classpath maps, nearest first, over the type
/// parameters of the classifier it belongs to.
fn builtin_faces_of(classpath: &Classpath, hierarchy: &[IrAppliedClassifier]) -> Vec<Ty> {
    let mut entries: Vec<_> = hierarchy
        .iter()
        .filter(|entry| {
            entry.depth > 0
                && classpath
                    .builtin_class_gsig_name(entry.classifier)
                    .is_some()
        })
        .collect();
    entries.sort_by_key(|entry| entry.depth);
    entries.into_iter().map(|entry| entry.applied).collect()
}

fn hierarchy_of(ir: &IrFile, classifier: TypeName) -> &[IrAppliedClassifier] {
    ir.classifier_hierarchies
        .get(&classifier)
        .map_or(&[], |hierarchy| hierarchy.as_slice())
}

/// The concrete instance methods `superclass` declares under the JVM names and descriptors the
/// builtin specifications bridge, each with the specification it realizes.
fn source_members<'a>(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    superclass: &SourceSuperclass<'_>,
    specifications: &'a [BridgeMember],
) -> Result<Vec<(&'a BridgeMember, InheritedMethod)>, crate::backend::SkipReason> {
    let mut members = Vec::new();
    for &function_id in &superclass.class.methods {
        let function = &ir.functions[function_id as usize];
        if function.is_static
            || function.body.is_none()
            || ir.method_visibility(function_id) == krusty::types::Visibility::Private
        {
            continue;
        }
        let descriptor = crate::ir_emit::function_descriptor(ir, override_results, function_id);
        // The member itself, or an override of it that narrows its parameters (`get(String)` of
        // `Map<String, V>`), which the class's override edge ties to the builtin declaration.
        let overridden_descriptors: Vec<String> = ir
            .function_overrides
            .get(&superclass.class.fq_name_id())
            .into_iter()
            .flatten()
            .filter(|edge| {
                !edge.suspend
                    && edge.name == function.name
                    && crate::bridges::implementation_function(ir, edge) == Some(function_id)
            })
            .map(|edge| {
                method_descriptor(
                    &jvm_tys(&edge.declared_parameters),
                    jvm_declared_ty(&edge.declared_result),
                )
            })
            .collect();
        let Some(specification) = specifications.iter().find(|specification| {
            specification.kotlin_jvm_name() == function.name
                && (specification.descriptor == descriptor
                    || overridden_descriptors.contains(&specification.descriptor))
        }) else {
            continue;
        };
        // A member signs its semantic types separately only where they mention a type parameter;
        // otherwise its declared types are the semantic ones. A generic member without the
        // recorded signature is a lowering gap, not a signature to guess.
        let (parameters, result) = match ir.member_semantic_sigs.get(&function_id) {
            Some((parameters, result)) => (parameters.clone(), *result),
            None if !function
                .params
                .iter()
                .chain(std::iter::once(&function.ret))
                .any(|ty| krusty::types::ty_mentions_any_param(*ty)) =>
            {
                (function.params.clone(), function.ret)
            }
            None => {
                return Err(crate::backend::SkipReason::InheritedCollectionBridges(
                    format!(
                        "missing checked member signature {}.{}",
                        superclass.class.fq_name_id().render(),
                        function.name
                    ),
                ));
            }
        };
        members.push((
            specification,
            InheritedMethod {
                name: function.name.clone(),
                descriptor,
                is_abstract: false,
                substitution: MethodSubstitution::Declared { parameters, result },
            },
        ));
    }
    Ok(members)
}

struct ListedInterfaceMember {
    physical_name: String,
    descriptor: String,
    parameter_names: Option<Vec<String>>,
    /// The declared result at the interface's type arguments.
    generic_result: Ty,
    /// Whether a non-builtin Java interface in the interface hierarchy redeclared it.
    from_java_interface: bool,
}

/// Every bridged member the first `count` listed interfaces declare, in kotlinc's order: fake
/// overrides follow the supertype declaration order, and a member keeps the place and parameter
/// names of the first supertype whose scope has it, whichever supertype implements it.
fn members_of_interfaces(
    ir: &IrFile,
    classpath: &Classpath,
    class: &IrClass,
    count: usize,
) -> Vec<ListedInterfaceMember> {
    let mut members: Vec<ListedInterfaceMember> = Vec::new();
    let interfaces = class
        .supertypes
        .iter()
        .filter(|supertype| supertype.non_null().obj_internal() != Some(class.superclass))
        .take(count);
    for supertype in interfaces {
        let Some(owner) = supertype.non_null().obj_internal() else {
            continue;
        };
        let faces = if classpath.builtin_class_gsig_name(owner).is_some() {
            vec![*supertype]
        } else if let Some(entries) = ir.classifier_hierarchies.get(&owner) {
            entries
                .iter()
                .filter(|entry| {
                    classpath
                        .builtin_class_gsig_name(entry.classifier)
                        .is_some()
                })
                .map(|entry| entry.applied)
                .collect()
        } else {
            applied_builtin_faces(classpath, *supertype)
        };
        for face in faces {
            for member in builtin_bridge_members(
                classpath,
                face,
                SlotMapping::Kotlin,
                jdk_members_are_java(ir),
            ) {
                if members.iter().any(|known| {
                    known.physical_name == member.physical_name
                        && known.descriptor == member.descriptor
                }) {
                    continue;
                }
                let (parameter_names, from_java_interface) =
                    match preceding_java_interface_declared_parameter_names(
                        ir,
                        classpath,
                        *supertype,
                        &member.physical_name,
                        &member.descriptor,
                    ) {
                        Some(java_names) => (java_names, true),
                        None => (Some(member.parameter_names), false),
                    };
                members.push(ListedInterfaceMember {
                    physical_name: member.physical_name,
                    descriptor: member.descriptor,
                    parameter_names,
                    generic_result: member.generic_result,
                    from_java_interface,
                });
            }
        }
    }
    members
}

/// If a non-builtin Java interface in the preceding interface hierarchy redeclares `name descriptor`,
/// its own classfile parameter names (often absent, yielding `None` -> `p0`) win over the Kotlin
/// builtin's names, matching kotlinc.
fn preceding_java_interface_declared_parameter_names(
    ir: &IrFile,
    classpath: &Classpath,
    start: Ty,
    name: &str,
    descriptor: &str,
) -> Option<Option<Vec<String>>> {
    let mut pending = VecDeque::from([start]);
    let mut seen = HashSet::default();
    while let Some(applied) = pending.pop_front() {
        let Some(owner) = applied.non_null().obj_internal() else {
            continue;
        };
        let jvm_owner = krusty::jvm::jvm_class_map::to_jvm_type_name(owner);
        if !seen.insert(jvm_owner) {
            continue;
        }
        if krusty::jvm::jvm_class_map::jvm_to_kotlin_builtin_metadata_name(jvm_owner).is_some() {
            continue;
        }
        if let Some(info) = classpath.find_name(jvm_owner) {
            if info.meta.is_present() {
                pending.extend(kotlin_supertypes(&info, applied));
            } else {
                if info
                    .methods
                    .iter()
                    .any(|method| method.name == name && method.descriptor == descriptor)
                {
                    return Some(classpath.java_member_parameter_names(
                        info.this_class,
                        name,
                        descriptor,
                    ));
                }
                pending.extend(applied_supertypes(&info, applied));
            }
        } else if let Some(entries) = ir.classifier_hierarchies.get(&owner) {
            pending.extend(entries.iter().map(|entry| entry.applied));
        }
    }
    None
}

#[derive(Clone)]
struct BridgeMember {
    source_name: String,
    physical_name: String,
    descriptor: String,
    kind: MappedBuiltinMemberKind,
    parameters: Vec<Ty>,
    generic_parameters: Vec<Ty>,
    parameter_accepts_null: Vec<bool>,
    /// Whether each position admits null as the builtin states it, whatever the Java member that
    /// realizes it does (`parameter_accepts_null` also holds a mapped JDK member's platform types).
    declared_accepts_null: Vec<bool>,
    /// The parameters as the builtin's Kotlin member states them (a substituted `Int` is `int`),
    /// where `parameters` holds the Java reference slots under a Java superclass.
    kotlin_parameters: Vec<Ty>,
    /// A mutable-only JDK member kotlinc's mapped scope adds to the builtin as a Java declaration,
    /// whose positions are platform types whatever class realizes it.
    mapped_jdk_member: bool,
    parameter_names: Vec<String>,
    result: Ty,
    generic_result: Ty,
    policy: Option<CollectionBridgePolicy>,
    slots: SlotMapping,
    /// kotlinc keeps the single `Int`-carried parameter of `MutableCollection.remove` boxed, so
    /// the member does not collide with `remove(int)`.
    boxes_int_carried_parameter: bool,
}

impl BridgeMember {
    /// kotlinc keeps the `Int`-carried element of `MutableCollection.remove` as the nullable box,
    /// which also accepts a null argument, so the member does not collide with `remove(int)`.
    fn boxed_int_carried_parameter(&self, ir: &IrFile) -> BridgeMember {
        let mut boxed = self.clone();
        if self.boxes_int_carried_parameter
            && self.parameters.len() == 1
            && self.generic_parameters.first().is_some_and(|parameter| {
                crate::collection_boxed_parameters::is_int_carried_parameter(ir, *parameter)
            })
        {
            boxed.parameters[0] = Ty::nullable(self.parameters[0]);
            boxed.parameter_accepts_null = vec![true];
        }
        boxed
    }

    /// The name a Kotlin declaration of the member has on the JVM: its getter for a property.
    fn kotlin_jvm_name(&self) -> String {
        if self.kind == MappedBuiltinMemberKind::Property {
            property_getter_name(&self.source_name)
        } else {
            self.source_name.clone()
        }
    }
}

/// A method of a superclass the subclass inherits, as that superclass publishes it.
#[derive(Clone)]
struct InheritedMethod {
    name: String,
    descriptor: String,
    is_abstract: bool,
    substitution: MethodSubstitution,
}

/// Where the types a superclass method has under the subclass's substitution come from.
#[derive(Clone)]
enum MethodSubstitution {
    /// A classfile method: its generic `Signature`, when it has one, else its descriptor.
    Classfile(Option<String>),
    /// A method of a class compiled in the same session: its declared parameters and result,
    /// before the class's type parameters are bound.
    Declared { parameters: Vec<Ty>, result: Ty },
}

/// Whether the members `node` contributes are stated over rigid type variables: the class itself
/// or a subclass of it in the chain purely implements the mutable collection, or, for an
/// interface default, the nearest class of the chain that implements that interface does.
fn states_members_rigidly(
    classpath: &Classpath,
    chain: &[AppliedClass],
    node: &AppliedClass,
    interface_default: bool,
) -> bool {
    if !interface_default {
        // A pure implementation's mutable collection edge states every member the class inherits
        // over the same rigid variables, so a member an ancestor declares is rigid too.
        return chain
            .iter()
            .take_while(|class| class.info.this_class != node.info.this_class)
            .chain(std::iter::once(node))
            .any(|class| {
                krusty::jvm::jvm_libraries::purely_implements_mapped_collection(&class.info)
            });
    }
    chain
        .iter()
        .find(|class| {
            interface_chain(
                classpath,
                dependency_interface_seeds(std::slice::from_ref(*class)),
            )
            .iter()
            .any(|interface| interface.info.this_class == node.info.this_class)
        })
        .is_some_and(|class| {
            krusty::jvm::jvm_libraries::purely_implements_mapped_collection(&class.info)
        })
}

#[derive(Clone)]
struct FoundMember {
    specification: BridgeMember,
    method: InheritedMethod,
    class_bindings: HashMap<String, Ty>,
    /// The declaration's parameter names, when the provider has them.
    declared_parameter_names: Option<Vec<String>>,
    /// Parameter names inherited from a Kotlin collection interface listed before a Java
    /// superclass.
    preceding_parameter_names: Option<Vec<String>>,
    /// Whether the member's position and scope come from an interface listed before the
    /// superclass.
    from_preceding_interface: bool,
    /// The result of the listed interface declaration that restates the Java superclass's member.
    restated_result: Option<Ty>,
    /// Declared by a Kotlin class under its Kotlin name, so not renamed there.
    kotlin_declared: bool,
    /// An interface default the superclass chain inherits; these follow the chain's members.
    interface_default: bool,
    /// The slot mapping of the superclass the member was read from.
    slots: SlotMapping,
    /// A class's member stated over a pure implementation's rigid variables: the builtin's own
    /// declaration, so a renamed one keeps the builtin's parameter names.
    stated_rigidly: bool,
}

/// Metadata owns the names of Kotlin parameters. Java names have already been normalized by the
/// declaration provider and are looked up by the physical method selected for the bridge.
fn declared_parameter_names(
    classpath: &Classpath,
    info: &ClassInfo,
    method: &MethodSig,
) -> Option<Vec<String>> {
    if !info.meta.is_present() {
        return classpath.java_member_parameter_names(
            info.this_class,
            &method.name,
            &method.descriptor,
        );
    }
    classpath
        .class_members(info)
        .class_functions
        .iter()
        .find(|function| {
            function.jvm_name == method.name
                && function.jvm_desc == Some(method.descriptor.as_str())
        })
        .map(|function| {
            function
                .value_params
                .iter()
                .map(|parameter| parameter.name.clone())
                .collect()
        })
}

#[derive(Clone)]
struct AppliedClass {
    info: Arc<ClassInfo>,
    applied: Ty,
    bindings: HashMap<String, Ty>,
}

fn direct_supertype(class: &IrClass) -> Option<Ty> {
    class
        .supertypes
        .iter()
        .copied()
        .find(|ty| ty.non_null().obj_internal() == Some(class.superclass))
}

/// The mapped builtin interfaces reached through the superclass's semantic hierarchy: the first
/// collection face, and every other builtin a JVM class realizes under its own names
/// (`kotlin.CharSequence` as `java.lang.CharSequence`, whose `length` is `length()` and `get` is
/// `charAt`). A Kotlin class's supertypes come from its metadata, so a Kotlin face keeps its own
/// mutability (`kotlin.collections.AbstractSet<E>` is a read-only `Set<E>` with no `remove`). A
/// Java class is walked through its generic signature, and the central JVM↔Kotlin class map
/// identifies the mutable semantic face of the Java collection it reaches, however the signature
/// reader spells it; no collection spelling is reconstructed here. A face's own supertypes are
/// the builtin's, which its members already include.
fn applied_builtin_faces(classpath: &Classpath, start: Ty) -> Vec<Ty> {
    let mut faces = Vec::new();
    let mut collection_face = false;
    let mut pending = VecDeque::from([(start, Declarer::Java)]);
    let mut seen = HashSet::default();
    while let Some((applied, declarer)) = pending.pop_front() {
        let Some(owner) = applied.non_null().obj_internal() else {
            continue;
        };
        let jvm_owner = krusty::jvm::jvm_class_map::to_jvm_type_name(owner);
        if !seen.insert((jvm_owner, declarer)) {
            continue;
        }
        // A superclass that IS a mapped builtin (`java.lang.Number`) is that builtin: its members
        // are inherited as declared, with nothing realized under another name to bridge.
        if applied == start
            && krusty::jvm::jvm_class_map::jvm_to_kotlin_builtin_metadata_name(jvm_owner).is_some()
        {
            break;
        }
        if let Some(kotlin) =
            krusty::jvm::jvm_class_map::jvm_collection_to_kotlin_mutable_type_name(jvm_owner)
        {
            if !collection_face {
                collection_face = true;
                faces.push(match declarer {
                    Declarer::Kotlin => applied.non_null(),
                    Declarer::Java => Ty::obj_args_name(kotlin, applied.non_null().type_args()),
                });
            }
            continue;
        }
        if let Some(kotlin) =
            krusty::jvm::jvm_class_map::jvm_to_kotlin_builtin_metadata_name(jvm_owner)
                .filter(|kotlin| *kotlin != krusty::types::wk::any())
        {
            faces.push(match declarer {
                Declarer::Kotlin => applied.non_null(),
                Declarer::Java => Ty::obj_args_name(kotlin, applied.non_null().type_args()),
            });
            continue;
        }
        let Some(info) = classpath.find_name(jvm_owner) else {
            continue;
        };
        if info.meta.class_visibility.is_some() {
            pending.extend(
                kotlin_supertypes(&info, applied)
                    .into_iter()
                    .map(|supertype| (supertype, Declarer::Kotlin)),
            );
        } else {
            pending.extend(
                applied_supertypes(&info, applied)
                    .into_iter()
                    .map(|supertype| (supertype, Declarer::Java)),
            );
        }
    }
    faces
}

/// Which language declared a supertype edge, and so what a mapped collection interface on it means.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Declarer {
    /// Kotlin metadata names the read-only or mutable interface it means.
    Kotlin,
    /// A Java collection interface is always the mutable one.
    Java,
}

/// A Kotlin class's metadata supertypes at the type arguments `applied` gives its parameters.
fn kotlin_supertypes(info: &ClassInfo, applied: Ty) -> Vec<Ty> {
    let bindings: HashMap<String, Ty> = info
        .meta
        .class_type_parameters
        .type_params()
        .iter()
        .cloned()
        .zip(applied.non_null().type_args().iter().copied())
        .collect();
    ty_subst_all(&info.meta.class_supertypes, &bindings)
}

fn java_superclass_chain(classpath: &Classpath, start: Ty) -> Vec<AppliedClass> {
    let mut chain = Vec::new();
    let mut applied = start;
    for _ in 0..64 {
        let Some(owner) = applied.non_null().obj_internal() else {
            break;
        };
        if owner == krusty::types::wk::java_object() {
            break;
        }
        let Some(info) = classpath.find_name(owner) else {
            break;
        };
        let bindings = class_bindings(&info, applied);
        let superclass = info.super_class;
        let next = superclass.and_then(|superclass| {
            applied_supertypes(&info, applied)
                .into_iter()
                .find(|ty| ty.non_null().obj_internal() == Some(superclass))
        });
        chain.push(AppliedClass {
            info,
            applied,
            bindings,
        });
        let Some(next) = next else { break };
        applied = next;
    }
    chain
}

/// Every interface the superclass chain implements, breadth first in declaration order.
fn interface_chain(classpath: &Classpath, seeds: Vec<Ty>) -> Vec<AppliedClass> {
    let mut interfaces = Vec::new();
    let mut seen = HashSet::default();
    let mut pending: VecDeque<Ty> = seeds.into();
    while let Some(applied) = pending.pop_front() {
        let Some(owner) = applied.non_null().obj_internal() else {
            continue;
        };
        if !seen.insert(owner) {
            continue;
        }
        let Some(info) = classpath.find_name(owner) else {
            continue;
        };
        pending.extend(applied_supertypes(&info, applied));
        let bindings = class_bindings(&info, applied);
        interfaces.push(AppliedClass {
            info,
            applied,
            bindings,
        });
    }
    interfaces
}

/// The interfaces a dependency superclass chain lists directly, as applied.
fn dependency_interface_seeds(chain: &[AppliedClass]) -> Vec<Ty> {
    chain
        .iter()
        .flat_map(|node| {
            applied_supertypes(&node.info, node.applied)
                .into_iter()
                .filter(|ty| ty.non_null().obj_internal() != node.info.super_class)
        })
        .collect()
}

/// The interfaces a source superclass lists directly, as the JVM classes they map to, at the
/// arguments its subclass applies to it. An interface this session compiles has no classfile to
/// read defaults from.
fn source_interface_seeds(superclass: &SourceSuperclass<'_>) -> Vec<Ty> {
    superclass
        .class
        .supertypes
        .iter()
        .filter(|supertype| {
            supertype.non_null().obj_internal() != Some(superclass.class.superclass)
        })
        .filter_map(|supertype| {
            let applied = ty_subst(*supertype, &superclass.bindings);
            let owner = applied.non_null().obj_internal()?;
            Some(Ty::obj_args_name(
                krusty::jvm::jvm_class_map::to_jvm_type_name(owner),
                applied.non_null().type_args(),
            ))
        })
        .collect()
}

fn class_bindings(info: &ClassInfo, applied: Ty) -> HashMap<String, Ty> {
    let formals = info
        .signature
        .as_deref()
        .and_then(krusty::jvm::jvm_libraries::parse_class_gsig)
        .map(|(formals, _, _)| formals)
        .unwrap_or_default();
    formals
        .into_iter()
        .zip(applied.non_null().type_args().iter().copied())
        .collect()
}

fn applied_supertypes(info: &ClassInfo, applied: Ty) -> Vec<Ty> {
    if let Some((formals, _, supertypes)) = info
        .signature
        .as_deref()
        .and_then(krusty::jvm::jvm_libraries::parse_class_gsig)
    {
        let bindings: HashMap<String, Ty> = formals
            .into_iter()
            .zip(applied.non_null().type_args().iter().copied())
            .collect();
        return ty_subst_all(&supertypes, &bindings);
    }
    info.super_class
        .into_iter()
        .chain(info.interfaces.iter_ids())
        .map(Ty::obj_name)
        .collect()
}

/// Whether a mutable-only JDK member a Kotlin collection base leaves inherited is the Java
/// declaration of kotlinc's mapped scope ([`Quirk::MutableOnlyJdkMemberKeepsKotlinSlots`]).
///
/// [`Quirk::MutableOnlyJdkMemberKeepsKotlinSlots`]: krusty::kotlin_version::Quirk::MutableOnlyJdkMemberKeepsKotlinSlots
fn jdk_members_are_java(ir: &IrFile) -> bool {
    !ir.reference
        .has(krusty::kotlin_version::Quirk::MutableOnlyJdkMemberKeepsKotlinSlots)
}

/// How a builtin member's type-parameter slots map onto the inherited JVM member.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotMapping {
    JavaReferences,
    Kotlin,
}

/// kotlinc's member order of a builtin: its declared functions, its declared properties, then the
/// fake overrides of what it inherits without redeclaring, properties before functions.
fn ordered_builtin_members(
    classpath: &Classpath,
    applied: Ty,
) -> Vec<(DecodedBuiltinMember, HashMap<String, Ty>)> {
    let Some(owner) = applied.non_null().obj_internal() else {
        return Vec::new();
    };
    let Some((formals, supertypes)) = classpath.builtin_class_gsig_name(owner) else {
        return Vec::new();
    };
    let bindings: HashMap<String, Ty> = formals
        .into_iter()
        .zip(applied.non_null().type_args().iter().copied())
        .collect();
    let (functions, properties): (Vec<_>, Vec<_>) = classpath
        .decoded_builtin_members_name(owner)
        .into_iter()
        .partition(|member| member.kind == MappedBuiltinMemberKind::Function);
    let own: Vec<(DecodedBuiltinMember, HashMap<String, Ty>)> = functions
        .into_iter()
        .chain(properties)
        .map(|member| (member, bindings.clone()))
        .collect();
    let same_member = |left: &DecodedBuiltinMember, right: &DecodedBuiltinMember| {
        left.kind == right.kind
            && left.source_name == right.source_name
            && left.descriptor == right.descriptor
    };
    let mut inherited: Vec<(DecodedBuiltinMember, HashMap<String, Ty>)> = Vec::new();
    for supertype in ty_subst_all(&supertypes, &bindings) {
        for (member, super_bindings) in ordered_builtin_members(classpath, supertype) {
            if !own
                .iter()
                .chain(&inherited)
                .any(|(known, _)| same_member(known, &member))
            {
                inherited.push((member, super_bindings));
            }
        }
    }
    let (inherited_functions, inherited_properties): (Vec<_>, Vec<_>) = inherited
        .into_iter()
        .partition(|(member, _)| member.kind == MappedBuiltinMemberKind::Function);
    own.into_iter()
        .chain(inherited_properties)
        .chain(inherited_functions)
        .collect()
}

fn builtin_bridge_members(
    classpath: &Classpath,
    start: Ty,
    slots: SlotMapping,
    jdk_members_are_java: bool,
) -> Vec<BridgeMember> {
    let mut members = Vec::new();
    for (declaration, bindings) in ordered_builtin_members(classpath, start) {
        let policy = classpath.collection_bridge_policy_name(
            declaration.declaration_owner,
            &declaration.source_name,
            &declaration.descriptor,
            declaration.kind,
        );
        let mapped = declaration.physical_name != declaration.source_name
            || declaration.kind == MappedBuiltinMemberKind::Property;
        if policy.is_none() && !mapped {
            continue;
        }
        // A mutable-only JDK member the builtin declares (`MutableMap.remove(key, value)`) is a
        // Java declaration in kotlinc's mapped scope: its positions are platform types, boxed
        // and null-accepting whatever language the superclass is written in. Kotlin 2.4 still
        // gives it the Kotlin slots ([`Quirk::MutableOnlyJdkMemberKeepsKotlinSlots`]).
        //
        // [`Quirk::MutableOnlyJdkMemberKeepsKotlinSlots`]: krusty::kotlin_version::Quirk::MutableOnlyJdkMemberKeepsKotlinSlots
        let jdk_origin = declaration.platform_dependent
            && jdk_members_are_java
            && crate::read_only_collection_stubs::is_mutable_only_jdk_member(
                krusty::jvm::jvm_class_map::to_jvm_type_name(declaration.declaration_owner),
                &declaration.physical_name,
                &declaration.descriptor,
            );
        // Its positions accept null under a Java superclass too, where every position already
        // is a Java reference slot.
        let accepts_null = jdk_origin;
        let jdk_origin = jdk_origin && slots == SlotMapping::Kotlin;
        let slots = if jdk_origin {
            SlotMapping::JavaReferences
        } else {
            slots
        };
        let boxes_int_carried_parameter =
            crate::read_only_collection_stubs::overridden_declaration_policy(
                classpath,
                declaration.declaration_owner,
                |owner| {
                    krusty::jvm::mapped_builtin_declarations::boxes_int_carried_collection_parameter(
                        owner,
                        &declaration.source_name,
                        &declaration.descriptor,
                        declaration.kind,
                    )
                    .then_some(())
                },
            )
            .is_some();
        members.push(BridgeMember {
            boxes_int_carried_parameter,
            source_name: declaration.source_name,
            physical_name: declaration.physical_name,
            descriptor: declaration.descriptor,
            kind: declaration.kind,
            parameter_accepts_null: declaration
                .generic_sig
                .params
                .iter()
                .map(|ty| accepts_null || specialized_slot_accepts_null(*ty, &bindings))
                .collect(),
            mapped_jdk_member: accepts_null,
            kotlin_parameters: declaration
                .generic_sig
                .params
                .iter()
                .map(|ty| ty_subst(*ty, &bindings))
                .collect(),
            declared_accepts_null: declaration
                .generic_sig
                .params
                .iter()
                .map(|ty| specialized_slot_accepts_null(*ty, &bindings))
                .collect(),
            parameters: declaration
                .generic_sig
                .params
                .iter()
                .map(|ty| match slots {
                    SlotMapping::JavaReferences => specialize_generic_slot(*ty, &bindings),
                    SlotMapping::Kotlin => ty_subst(*ty, &bindings),
                })
                .collect(),
            generic_parameters: declaration
                .generic_sig
                .params
                .iter()
                .map(|ty| ty_subst(*ty, &bindings))
                .collect(),
            parameter_names: declaration.parameter_names,
            result: specialize_generic_slot(declaration.generic_sig.ret, &bindings),
            generic_result: ty_subst(declaration.generic_sig.ret, &bindings),
            policy,
            slots,
        });
    }
    members
}

/// The specialization's result with the nullability its builtin declares: `Map.get` answers `V?`,
/// so over `V = Key` it answers the boxed `Key?`, not the carrier of a non-null `Key`.
fn declared_result(ir: &IrFile, specification: &BridgeMember) -> Ty {
    let result = specification.result;
    if specification.generic_result.is_nullable()
        && crate::value_classes::unboxed_value_class_parameter(ir, result).is_some()
    {
        Ty::nullable(result)
    } else {
        result
    }
}

fn carrier_of(ir: &IrFile, ty: Ty) -> Ty {
    crate::value_classes::unboxed_value_class_parameter(ir, ty).map_or(ty, |(_, carrier)| carrier)
}

fn unboxed_value_class_parameter_class(ir: &IrFile, ty: Ty) -> Option<TypeName> {
    crate::value_classes::unboxed_value_class_parameter(ir, ty).map(|(class, _)| class)
}

/// A non-null value-class result travels as its carrier; a nullable one (`Map.get`'s `V?`) stays
/// the box.
/// The parameter `MutableCollection.remove` takes when its element is `Int`-carried: the box, so
/// the member does not collide with `remove(int)`.
fn boxed_int_carried(ir: &IrFile, specification: &BridgeMember, parameter: Ty) -> Ty {
    if specification.boxes_int_carried_parameter
        && specification.parameters.len() == 1
        && crate::collection_boxed_parameters::is_int_carried_parameter(ir, parameter)
    {
        jvm_declared_ty(&Ty::nullable(parameter))
    } else {
        parameter
    }
}

fn physical_result(ir: &IrFile, specification: &BridgeMember, ty: Ty) -> Ty {
    if specification.generic_result.is_nullable() {
        ty
    } else {
        carrier_of(ir, ty)
    }
}

fn specialize_generic_slot(declared: Ty, bindings: &HashMap<String, Ty>) -> Ty {
    let substituted = ty_subst(declared, bindings);
    if declared
        .non_null()
        .ty_param_name()
        .is_some_and(|name| bindings.contains_key(name))
    {
        reference_of(substituted)
    } else {
        substituted
    }
}

fn specialized_slot_accepts_null(declared: Ty, bindings: &HashMap<String, Ty>) -> bool {
    let substituted = ty_subst(declared, bindings);
    substituted.admits_null()
        || (declared
            .non_null()
            .ty_param_name()
            .is_some_and(|name| bindings.contains_key(name))
            && substituted.upper_bound_admits_null())
}

/// kotlinc groups overloads of one Kotlin name together, then emits the members a Java class
/// realizes under a renamed physical name, then the interface defaults no superclass member's name
/// already grouped (`getOrDefault` after `keys`, while `remove(K, V)` joins `remove(K)`).
fn order_members(found: Vec<FoundMember>) -> Vec<FoundMember> {
    let mut grouped = Vec::new();
    let mut used = vec![false; found.len()];
    for index in 0..found.len() {
        if used[index] {
            continue;
        }
        used[index] = true;
        let preceding_group = found[index].from_preceding_interface;
        let default_group = found[index].interface_default;
        grouped.push((preceding_group, default_group, found[index].clone()));
        let name = &found[index].specification.source_name;
        for later in index + 1..found.len() {
            if !used[later] && found[later].specification.source_name == *name {
                used[later] = true;
                grouped.push((preceding_group, default_group, found[later].clone()));
            }
        }
    }
    // Stable: each rank keeps the grouped order.
    grouped.sort_by_key(|(preceding_group, default_group, _)| {
        if *preceding_group {
            0
        } else if *default_group {
            3
        } else {
            1
        }
    });
    grouped.into_iter().map(|(_, _, member)| member).collect()
}

/// What the superclasses of a class already publish, which its own bridges must not repeat.
#[derive(Clone, Copy)]
struct SuperclassFacts<'a, 'b> {
    override_results: &'a crate::override_results::OverrideResults,
    abstract_overrides: &'a crate::abstract_builtin_overrides::AbstractBuiltinOverrides,
    planned: &'a InheritedCollectionBridges,
    sources: &'a [SourceSuperclass<'b>],
}

fn member_bridges(
    ir: &IrFile,
    class: &IrClass,
    classpath: &Classpath,
    facts: &SuperclassFacts<'_, '_>,
    member: FoundMember,
) -> BridgeSelection {
    let SuperclassFacts {
        override_results, ..
    } = *facts;
    let boxed_specification = member.specification.boxed_int_carried_parameter(ir);
    let specification = &boxed_specification;
    let specialized_name = specification.kotlin_jvm_name();
    // The entry is the fake override itself, so its name is mangled over its own substituted
    // signature when that mentions a value class (`get-imQSdUA` for `Map<Key, V>`).
    let declared_result = declared_result(ir, specification);
    let emitted_name = if specification.kind == MappedBuiltinMemberKind::Function {
        crate::value_classes::member_names::member_jvm_name(
            ir,
            &specialized_name,
            // The name is mangled over the declared parameters: the box only changes the
            // physical slot, not the semantic type the hash covers.
            &member.specification.parameters,
            &declared_result,
        )
    } else {
        specialized_name.clone()
    };
    let Some((substituted_parameters, substituted_result)) =
        substituted_method(&member.method, &member.class_bindings, specification)
    else {
        return BridgeSelection::default();
    };
    let substituted_parameters: Vec<Ty> = substituted_parameters
        .iter()
        .map(|parameter| carrier_of(ir, *parameter))
        .map(|parameter| boxed_int_carried(ir, specification, parameter))
        .collect();
    // A renamed final bridge of a Kotlin declaration returns the substituted result's own JVM form:
    // the `int` of an `Int` element, which unboxes the `Integer removeAt(int)` it calls. A Java
    // superclass's member keeps the box unless a listed interface restates it.
    let renamed = specialized_name != specification.physical_name;
    let substituted_result = match member.restated_result {
        // The restating declaration states the result itself: a Java superclass fixes the
        // element as `java.lang.Integer`, while `MutableList<Int>` says `Int`.
        Some(result) if renamed && !result.is_nullable() => carrier_of(ir, result),
        _ if renamed && specification.slots == SlotMapping::Kotlin => {
            physical_result(ir, specification, specification.generic_result)
        }
        _ => physical_result(ir, specification, substituted_result),
    };
    let Some((_, super_result)) =
        krusty::jvm::jvm_libraries::parse_method_desc(&member.method.descriptor)
    else {
        return BridgeSelection::default();
    };
    let substituted_descriptor = descriptor(&substituted_parameters, substituted_result);
    let replaced_ordinary = replaceable_inherited_property_bridge(
        class,
        &specialized_name,
        &specification.physical_name,
    );
    // A generic property override has an erased Object bridge, but kotlinc's inherited entry uses
    // the boxed specialization (`Integer`) between that bridge and the primitive Java method.
    let specialized_result = if replaced_ordinary.as_ref().is_some_and(|bridge| {
        jvm_declared_ty(&bridge.result).is_reference()
            && jvm_declared_ty(&specification.result).is_jvm_scalar()
    }) {
        Ty::nullable(specification.result)
    } else {
        declared_result
    };
    let result_class = unboxed_value_class_parameter_class(ir, specialized_result);
    let specialized_result = carrier_of(ir, specialized_result);
    // A value-class parameter of the specialization holds its carrier (`containsKey-imQSdUA(int)`).
    let entry_parameters: Vec<Ty> = specification
        .parameters
        .iter()
        .map(|parameter| {
            crate::value_classes::unboxed_value_class_parameter(ir, *parameter)
                .map_or(*parameter, |(_, carrier)| carrier)
        })
        .collect();
    let specialized_descriptor = descriptor(&entry_parameters, specialized_result);
    // A source superclass's override that narrows the builtin's signature (`get(String)` of
    // `Map<String, V>`, `contains(T)` of `T : Entity`) wrote the bridges of its slot itself; a
    // subclass's fake override of it adds none.
    if matches!(
        member.method.substitution,
        MethodSubstitution::Declared { .. }
    ) && member.method.descriptor != specification.descriptor
    {
        return BridgeSelection::default();
    }
    if specialized_name == specification.physical_name
        && specialized_descriptor == substituted_descriptor
    {
        return BridgeSelection::default();
    }
    if ordinary_bridge_covers_source(class, &specification.physical_name, &substituted_descriptor)
        || (ordinary_bridge_covers_source(class, &specialized_name, &specialized_descriptor)
            && replaced_ordinary.is_none())
    {
        return BridgeSelection::default();
    }
    let declared = declares(
        ir,
        class,
        override_results,
        &specialized_name,
        &specialized_descriptor,
    );
    if inherits_final(
        ir,
        facts,
        classpath,
        class,
        &specification.physical_name,
        &substituted_descriptor,
    ) || (declared && specialized_name == specification.physical_name)
    {
        return BridgeSelection::default();
    }
    if declared {
        // The class declares the renamed member itself (`removeAt(int): String`), and its ordinary
        // override bridge (`Object removeAt(int)`) covers the erased slot. kotlinc still publishes
        // the final bridge under the physical name at the substituted types
        // (`final String remove(int)`), written just before that override bridge.
        let bridge = checked_bridge(CheckedBridgeInput {
            ir,
            specification,
            name: specification.physical_name.clone(),
            parameters: substituted_parameters,
            result: substituted_result,
            delegate_name: &specialized_name,
            delegate_descriptor: &specialized_descriptor,
            delegate_result: specialized_result,
            boxed_result: result_class,
            access: InheritedCollectionBridgeAccess::Final,
            signature: None,
        });
        let erased_descriptor = member.method.descriptor.clone();
        return BridgeSelection {
            before_ordinary: vec![((specialized_name, erased_descriptor), bridge)],
            ..BridgeSelection::default()
        };
    }
    // The Java superclass's own method under the builtin's Kotlin name is an unrelated member
    // that the renamed face does not override (`CharBuffer.get(int)` beside `charAt(int)`).
    // kotlinc still emits the face's entry under that name, which overrides the Java method, or
    // fails to load when it is final ([`Quirk::JavaRenamedBuiltinEntryOverridesJavaMember`]).
    //
    // [`Quirk::JavaRenamedBuiltinEntryOverridesJavaMember`]: krusty::kotlin_version::Quirk::JavaRenamedBuiltinEntryOverridesJavaMember
    if specialized_name != specification.physical_name
        && !ir
            .reference
            .has(krusty::kotlin_version::Quirk::JavaRenamedBuiltinEntryOverridesJavaMember)
        && inherits_method(
            ir,
            facts,
            classpath,
            class,
            &specialized_name,
            &specialized_descriptor,
        )
    {
        return BridgeSelection::default();
    }

    let physical_signature = if specification.kind == MappedBuiltinMemberKind::Property {
        Some(InheritedBridgeSignature {
            parameters: Vec::new(),
            result: specification.result,
        })
    } else {
        Some(inherited_special_method_signature(
            specification,
            &substituted_parameters,
            substituted_result,
        ))
    };
    let mut bridges = vec![InheritedCollectionBridge {
        name: emitted_name.clone(),
        parameters: entry_parameters,
        // A Java method has no parameter names to keep (kotlinc's generated `p0`); a preceding Kotlin
        // collection interface, a Kotlin fake override, or an interface default the builtin
        // declares, keeps the builtin's.
        parameter_names: match (
            member
                .preceding_parameter_names
                .as_ref()
                .filter(|_| !member.kotlin_declared),
            &member.declared_parameter_names,
            specification.slots,
        ) {
            (Some(names), _, _) => names.clone(),
            (None, Some(names), _) => names.clone(),
            // A member kotlinc renames (`remove(int)` as `removeAt`) is the builtin's declaration,
            // which names its parameter.
            (None, None, SlotMapping::JavaReferences)
                if !member.interface_default
                    && !(member.stated_rigidly && emitted_name != specification.physical_name) =>
            {
                (0..specification.parameters.len())
                    .map(crate::parameter_names::inherited_collection_specialized_local)
                    .collect()
            }
            (None, None, _) => specification.parameter_names.clone(),
        },
        result: specialized_result,
        // The entry is the fake override itself, signed at its specialized types with each
        // class type parameter erased (`contains(Ljava/util/Map$Entry<LZ;LZ;>;)Z`;
        // `getValues()Ljava/util/Collection<Ljava/lang/Object;>;` on `C<T> : HashMap<T, T>`).
        // An abstract superclass method keeps that specialization abstract.
        body: {
            let signature = Some(InheritedBridgeSignature {
                parameters: specification
                    .parameters
                    .iter()
                    .map(|parameter| erase_type_parameters(*parameter))
                    .collect(),
                result: erase_type_parameters(specialized_result),
            });
            if member.method.is_abstract {
                InheritedCollectionBridgeBody::Abstract { signature }
            } else {
                InheritedCollectionBridgeBody::SuperDelegate {
                    owner: class.superclass,
                    name: member.method.name.clone(),
                    descriptor: member.method.descriptor.clone(),
                    delegate_result: super_result,
                    boxed_result: result_class,
                    boxed_parameters: specification
                        .parameters
                        .iter()
                        .map(|parameter| {
                            crate::value_classes::unboxed_value_class_parameter(ir, *parameter)
                                .map(|(class, _)| class)
                        })
                        .collect(),
                    signature,
                }
            }
        },
    }];

    // A superclass specialized over its own type parameter may already publish the erased
    // barrier as final (`final Object get(Object)` of `H<V> : HashMap<String, V>`). One whose own
    // view of the member is already narrowed (`K<K1> : HashMap<K1, String>` returns `String`)
    // leaves no erased slot for a subclass to guard, whether or not it wrote a bridge itself.
    let needs_erased_barrier = specification.policy.is_some()
        && member.method.descriptor != substituted_descriptor
        && !narrowed_by_superclass(ir, classpath, facts, &member.method, specification)
        && !inherits_final(
            ir,
            facts,
            classpath,
            class,
            &specification.physical_name,
            &member.method.descriptor,
        );
    if needs_erased_barrier {
        let Some((parameters, result)) =
            krusty::jvm::jvm_libraries::parse_method_desc(&member.method.descriptor)
        else {
            return BridgeSelection::default();
        };
        bridges.push(checked_bridge(CheckedBridgeInput {
            ir,
            specification,
            name: specification.physical_name.clone(),
            parameters,
            result,
            delegate_name: &emitted_name,
            delegate_descriptor: &specialized_descriptor,
            delegate_result: specialized_result,
            boxed_result: result_class,
            access: InheritedCollectionBridgeAccess::FinalSynthetic,
            signature: None,
        }));
    }
    bridges.push(checked_bridge(CheckedBridgeInput {
        ir,
        specification,
        name: specification.physical_name.clone(),
        parameters: substituted_parameters,
        result: substituted_result,
        delegate_name: &emitted_name,
        delegate_descriptor: &specialized_descriptor,
        delegate_result: specialized_result,
        boxed_result: result_class,
        access: InheritedCollectionBridgeAccess::Final,
        signature: physical_signature,
    }));
    // A Kotlin superclass's renamed member keeps its erased slot, which an ordinary bridge to the
    // specialization overrides (`Object removeAt(int)` beside `abstract String removeAt(int)`).
    if member.method.name == specialized_name
        && specialized_name != specification.physical_name
        && member.method.descriptor != specialized_descriptor
    {
        let Some((parameters, result)) =
            krusty::jvm::jvm_libraries::parse_method_desc(&member.method.descriptor)
        else {
            return BridgeSelection::default();
        };
        bridges.push(checked_bridge(CheckedBridgeInput {
            ir,
            specification,
            name: emitted_name.clone(),
            parameters,
            result,
            delegate_name: &emitted_name,
            delegate_descriptor: &specialized_descriptor,
            delegate_result: specialized_result,
            boxed_result: result_class,
            access: InheritedCollectionBridgeAccess::Synthetic,
            signature: None,
        }));
    }
    if let Some(ordinary) = &replaced_ordinary {
        if ordinary.descriptor != specialized_descriptor {
            bridges.push(checked_bridge(CheckedBridgeInput {
                ir,
                specification,
                name: ordinary.name.clone(),
                parameters: ordinary.parameters.clone(),
                result: ordinary.result,
                delegate_name: &emitted_name,
                delegate_descriptor: &specialized_descriptor,
                delegate_result: specialized_result,
                boxed_result: result_class,
                access: InheritedCollectionBridgeAccess::Synthetic,
                signature: None,
            }));
        }
    }
    BridgeSelection {
        bridges,
        replaced_ordinary: replaced_ordinary
            .map(|bridge| (bridge.name, bridge.descriptor))
            .into_iter()
            .collect(),
        before_ordinary: Vec::new(),
    }
}

/// Whether a superclass compiled in this session already sees the dependency member `method` under
/// a descriptor other than the declared one, at its own type arguments.
fn narrowed_by_superclass(
    ir: &IrFile,
    classpath: &Classpath,
    facts: &SuperclassFacts<'_, '_>,
    method: &InheritedMethod,
    specification: &BridgeMember,
) -> bool {
    let Some(dependency) = facts.sources.last().map(|last| last.class.superclass) else {
        return false;
    };
    facts.sources.iter().any(|source| {
        let Some(applied) = applied_superclass(ir, source.class, dependency) else {
            return false;
        };
        let chain = java_superclass_chain(classpath, applied);
        let defaults = interface_chain(classpath, dependency_interface_seeds(&chain));
        chain
            .iter()
            .chain(&defaults)
            .find(|node| {
                node.info.methods.iter().any(|declared| {
                    declared.name == method.name && declared.descriptor == method.descriptor
                })
            })
            .and_then(|node| substituted_method(method, &node.bindings, specification))
            .is_some_and(|(parameters, result)| {
                descriptor(&parameters, result) != method.descriptor
            })
    })
}

fn substituted_method(
    method: &InheritedMethod,
    bindings: &HashMap<String, Ty>,
    specification: &BridgeMember,
) -> Option<(Vec<Ty>, Ty)> {
    let slots = specification.slots;
    match &method.substitution {
        MethodSubstitution::Classfile(None) => {
            krusty::jvm::jvm_libraries::parse_method_desc(&method.descriptor)
        }
        MethodSubstitution::Classfile(Some(raw_signature)) => {
            let signature = krusty::jvm::jvm_libraries::parse_method_gsig(raw_signature)?;
            let parameters = signature
                .params
                .iter()
                .map(|ty| match slots {
                    SlotMapping::JavaReferences => specialize_generic_slot(*ty, bindings),
                    SlotMapping::Kotlin => ty_subst(*ty, bindings),
                })
                .collect();
            let result = specialize_generic_slot(signature.ret, bindings);
            Some((parameters, result))
        }
        MethodSubstitution::Declared { parameters, result } => {
            // A type-safe member's checked parameters are the erased `Object` its special
            // signature declares, whatever the class's substitution makes of them.
            let (erased, _) = krusty::jvm::jvm_libraries::parse_method_desc(&method.descriptor)?;
            let checked = |index: usize| {
                specification.policy.is_some_and(|policy| {
                    policy
                        .checked_parameters
                        .iter()
                        .any(|checked| usize::from(*checked) == index)
                })
            };
            let parameters = parameters
                .iter()
                .enumerate()
                .map(|(index, ty)| match erased.get(index) {
                    Some(&erased) if checked(index) => erased,
                    _ => ty_subst(*ty, bindings),
                })
                .collect();
            Some((parameters, specialize_generic_slot(*result, bindings)))
        }
    }
}

struct CheckedBridgeInput<'a> {
    ir: &'a IrFile,
    specification: &'a BridgeMember,
    name: String,
    parameters: Vec<Ty>,
    result: Ty,
    delegate_name: &'a str,
    delegate_descriptor: &'a str,
    delegate_result: Ty,
    boxed_result: Option<TypeName>,
    access: InheritedCollectionBridgeAccess,
    signature: Option<InheritedBridgeSignature>,
}

fn checked_bridge(input: CheckedBridgeInput<'_>) -> InheritedCollectionBridge {
    let CheckedBridgeInput {
        ir,
        specification,
        name,
        parameters,
        result,
        delegate_name,
        delegate_descriptor,
        delegate_result,
        boxed_result,
        access,
        signature,
    } = input;
    let checks = specification
        .policy
        .into_iter()
        .flat_map(|policy| policy.checked_parameters.iter().copied())
        .filter_map(|parameter| {
            let semantic = specification
                .parameters
                .get(usize::from(parameter))
                .copied()?;
            Some(InheritedCollectionCheck {
                parameter,
                class_name: class_name(reference_of(semantic)),
                tested: semantic,
                nullable: specification
                    .parameter_accepts_null
                    .get(usize::from(parameter))
                    .copied()
                    .unwrap_or_else(|| semantic.admits_null()),
                jumps_past_type_test: specification.boxes_int_carried_parameter
                    && !ir
                        .reference
                        .has(krusty::kotlin_version::Quirk::BoxedIntRemoveBridgeJoinsNullTest),
                unbox: false,
            })
        })
        .collect();
    let cast_arguments = parameters
        .iter()
        .zip(&specification.parameters)
        .enumerate()
        .filter(|(_, (physical, semantic))| {
            physical.is_reference()
                && descriptor_of(**physical) != descriptor_of(**semantic)
                && semantic.is_reference()
        })
        .map(|(index, (_, semantic))| InheritedCollectionCheck {
            parameter: u16::try_from(index).expect("bridge parameter count fits u16"),
            class_name: class_name(reference_of(*semantic)),
            tested: *semantic,
            nullable: false,
            jumps_past_type_test: false,
            unbox: crate::value_classes::unboxed_value_class_parameter(ir, *semantic).is_some(),
        })
        .collect();
    assert_eq!(
        parameters.len(),
        specification.parameter_names.len(),
        "an inherited collection bridge retains every metadata parameter identity"
    );
    InheritedCollectionBridge {
        name,
        parameters,
        parameter_names: specification.parameter_names.clone(),
        result,
        body: InheritedCollectionBridgeBody::Checked {
            access,
            checks,
            failure: specification.policy.map(|policy| policy.failure),
            delegate_name: delegate_name.to_string(),
            delegate_descriptor: delegate_descriptor.to_string(),
            delegate_result,
            boxed_result,
            cast_arguments,
            signature,
        },
    }
}

fn ordinary_bridge_covers_source(class: &IrClass, name: &str, expected_descriptor: &str) -> bool {
    class.bridges.iter().any(|bridge| {
        bridge.name == name
            && descriptor(&bridge.erased_params, bridge.erased_ret) == expected_descriptor
    })
}

/// A property satisfied only by an inherited Java method needs kotlinc's inherited pair instead
/// of the ordinary synthetic override bridge. The pair calls the Java superclass with
/// `invokespecial`, then publishes the final mapped-name bridge back to that entry.
fn replaceable_inherited_property_bridge(
    class: &IrClass,
    source_name: &str,
    physical_name: &str,
) -> Option<ReplacedPropertyBridge> {
    class.bridges.iter().find_map(|bridge| {
        (bridge.kind == krusty::ir::BridgeKind::PropertyGetter
            && bridge.target_function.is_none()
            && bridge.property_implementation.is_none()
            && bridge.name == source_name
            && bridge.target_name.as_deref() == Some(physical_name)
            && bridge.erased_params.is_empty())
        .then(|| ReplacedPropertyBridge {
            name: bridge.name.clone(),
            parameters: bridge.erased_params.clone(),
            result: bridge.erased_ret,
            descriptor: descriptor(&bridge.erased_params, bridge.erased_ret),
        })
    })
}

fn declares(
    ir: &IrFile,
    class: &IrClass,
    override_results: &crate::override_results::OverrideResults,
    name: &str,
    descriptor: &str,
) -> bool {
    class.methods.iter().any(|function| {
        let declaration = &ir.functions[*function as usize];
        declaration.name == name
            && crate::ir_emit::function_descriptor(ir, override_results, *function) == descriptor
    })
}

/// Whether a superclass of `class` publishes the final special bridge `name` `descriptor`.
fn inherits_final(
    ir: &IrFile,
    facts: &SuperclassFacts<'_, '_>,
    classpath: &Classpath,
    class: &IrClass,
    name: &str,
    descriptor_: &str,
) -> bool {
    let SuperclassFacts {
        abstract_overrides,
        planned,
        sources,
        ..
    } = *facts;
    sources.iter().any(|superclass| {
        source_superclass_finals(
            ir,
            classpath,
            hierarchy_of(ir, superclass.class.fq_name_id()),
        )
        .iter()
        .any(|(final_name, final_descriptor)| final_name == name && final_descriptor == descriptor_)
            || planned
                .for_class(superclass.class.fq_name_id())
                .iter()
                .any(|bridge| {
                    matches!(bridge.body, InheritedCollectionBridgeBody::Checked { .. })
                        && bridge.name == name
                        && descriptor(&bridge.parameters, bridge.result) == descriptor_
                })
            || abstract_overrides
                .final_bridges(superclass.class.fq_name_id())
                .iter()
                .any(|(bridge_name, bridge_descriptor)| {
                    bridge_name == name && bridge_descriptor == descriptor_
                })
            || superclass.class.bridges.iter().any(|bridge| {
                bridge.special
                    && bridge.name == name
                    && descriptor(&bridge.erased_params, bridge.erased_ret) == descriptor_
            })
    }) || inherits_matching(
        classpath,
        sources
            .last()
            .map_or(class.superclass, |last| last.class.superclass),
        name,
        descriptor_,
        MethodSig::is_final,
    )
}

/// Whether a superclass of `class` declares an instance method `name` `descriptor` a subclass
/// would override.
fn inherits_method(
    ir: &IrFile,
    facts: &SuperclassFacts<'_, '_>,
    classpath: &Classpath,
    class: &IrClass,
    name: &str,
    descriptor_: &str,
) -> bool {
    let SuperclassFacts {
        override_results,
        abstract_overrides,
        planned,
        sources,
    } = *facts;
    sources.iter().any(|superclass| {
        planned
            .for_class(superclass.class.fq_name_id())
            .iter()
            .any(|bridge| {
                bridge.name == name && descriptor(&bridge.parameters, bridge.result) == descriptor_
            })
            || abstract_overrides
                .for_class(superclass.class.fq_name_id())
                .iter()
                .any(|member| {
                    member.name == name
                        && method_descriptor(
                            &member.physical_parameters(),
                            member.physical_result(),
                        ) == descriptor_
                })
            || superclass.class.methods.iter().any(|&function| {
                let declaration = &ir.functions[function as usize];
                !declaration.is_static
                    && ir.method_visibility(function) != krusty::types::Visibility::Private
                    && declaration.name == name
                    && crate::ir_emit::function_descriptor(ir, override_results, function)
                        == descriptor_
            })
    }) || inherits_matching(
        classpath,
        sources
            .last()
            .map_or(class.superclass, |last| last.class.superclass),
        name,
        descriptor_,
        |method| !method.is_private() && !method.is_static(),
    )
}

fn inherits_matching(
    classpath: &Classpath,
    mut next: TypeName,
    name: &str,
    descriptor: &str,
    matches: impl Fn(&MethodSig) -> bool,
) -> bool {
    for _ in 0..64 {
        if next == krusty::types::wk::java_object() {
            return false;
        }
        let Some(info) = classpath.find_name(next) else {
            return false;
        };
        if info
            .methods
            .iter()
            .any(|method| method.name == name && method.descriptor == descriptor && matches(method))
        {
            return true;
        }
        match info.super_class {
            Some(superclass) => next = superclass,
            None => return false,
        }
    }
    false
}

/// The final checked entry of a special member keeps each specialized position its JVM slot
/// already erases to, while a type-checked input remains the erased JVM slot. `Map.getOrDefault` on
/// `Map<String, V>` is therefore `(Object, V): V`: the checked key stays `Object`, but the default
/// and result retain `V`, as `Map<String, Box<out CharSequence>>` retains `Box<out CharSequence>`.
/// A member whose every position is its erased slot (the two-argument `remove`, whose key and
/// value are both checked) signs nothing beyond its descriptor and carries no generic signature.
fn inherited_special_method_signature(
    specification: &BridgeMember,
    physical_parameters: &[Ty],
    physical_result: Ty,
) -> InheritedBridgeSignature {
    let specialized = |physical: Ty, semantic: Ty| {
        if descriptor_of(semantic) == descriptor_of(physical) {
            semantic
        } else {
            physical
        }
    };
    let checked = |index: usize| {
        specification.policy.as_ref().is_some_and(|policy| {
            policy
                .checked_parameters
                .iter()
                .any(|&parameter| usize::from(parameter) == index)
        })
    };
    InheritedBridgeSignature {
        parameters: physical_parameters
            .iter()
            .zip(&specification.generic_parameters)
            .enumerate()
            .map(|(index, (&physical, &semantic))| {
                if checked(index) {
                    physical
                } else {
                    specialized(physical, semantic)
                }
            })
            .collect(),
        result: specialized(physical_result, specification.generic_result),
    }
}

/// kotlinc's `eraseTypeParameters`: every type-parameter occurrence becomes its erased upper bound,
/// the classifier its bound chain ends at, applied to star projections (`T : Comparable<T>` is
/// `Comparable<*>`). A class application keeps its arguments and their projections, erased in turn.
fn erase_type_parameters(ty: Ty) -> Ty {
    match ty.kind() {
        TyKind::TyParam(..) => {
            let erased = erased_upper_bound(ty);
            if ty.is_nullable() {
                Ty::nullable(erased)
            } else {
                erased
            }
        }
        TyKind::Nullable(inner) => Ty::nullable(erase_type_parameters(inner)),
        TyKind::DefinitelyNotNull(inner) => erase_type_parameters(inner).non_null(),
        TyKind::OutProjection(inner) => Ty::out_projection(erase_type_parameters(inner)),
        TyKind::InProjection(inner) => Ty::in_projection(erase_type_parameters(inner)),
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            name,
            &arguments
                .iter()
                .map(|argument| erase_type_parameters(*argument))
                .collect::<Vec<_>>(),
        ),
        _ => ty,
    }
}

/// kotlinc's `erasedUpperBound` of a type-parameter occurrence, star-projected and non-null: the
/// common erasure ([`krusty::ir::erased_occurrence`]), `Any` where it has none.
fn erased_upper_bound(ty: Ty) -> Ty {
    krusty::ir::erased_occurrence(ty).map_or(Ty::obj("kotlin/Any"), Ty::non_null)
}

fn reference_of(ty: Ty) -> Ty {
    let ty = ty.non_null();
    if let Some(boxed) = ty.boxed_ref() {
        return boxed;
    }
    match ty.kind() {
        TyKind::STRING => Ty::obj("java/lang/String"),
        TyKind::TyParam(_, bound) => reference_of(bound),
        TyKind::DefinitelyNotNull(inner) => reference_of(inner),
        TyKind::StarProjection(_) | TyKind::OutProjection(_) | TyKind::InProjection(_) => {
            Ty::obj("java/lang/Object")
        }
        TyKind::Obj(name, arguments) => Ty::obj_args_name(name, arguments.as_slice()),
        _ => Ty::obj("java/lang/Object"),
    }
}

fn class_name(ty: Ty) -> String {
    ty.obj_internal()
        .map(owned_classfile_internal_name)
        .unwrap_or_else(|| "java/lang/Object".to_string())
}

fn descriptor(parameters: &[Ty], result: Ty) -> String {
    method_descriptor(&jvm_tys(parameters), jvm_declared_ty(&result))
}

fn descriptor_of(ty: Ty) -> String {
    krusty::jvm::names::type_descriptor(jvm_declared_ty(&ty))
}

fn is_instance_api(method: &MethodSig) -> bool {
    method.name != "<init>"
        && method.name != "<clinit>"
        && !method.is_static()
        && !method.is_private()
        && !method.is_compiler_generated()
        && (method.is_public() || method.is_protected())
}
