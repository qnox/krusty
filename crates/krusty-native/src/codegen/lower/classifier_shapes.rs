//! Target representation shapes selected from exact declaration identities and frozen hierarchy
//! facts. Standard-library identities are native-backend implementation keys; they do not enter
//! provider records or common IR as a parallel semantic-role taxonomy.

use krusty::backend::BackendClassifierSource;
use krusty::ir::TypeCheckRole;
use krusty::ir::{ClassId, IrFile};
use krusty::types::{ClassifierRole, CollectionKind, MappedCollection, Ty, TypeName};

use super::super::super::intrinsics::CollectionShape;
use super::FileLowering;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StandardCollectionImplementation {
    List,
    Map,
    Set,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IntegralRangeElement {
    Int,
    Long,
    Char,
    UInt,
    ULong,
}

fn is_identity(internal: TypeName, names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| super::super::super::intrinsics::classifier_matches(internal, name))
}

/// The library's collection classes whose instances the runtime makes.
const RUNTIME_COLLECTIONS: &[(&str, StandardCollectionImplementation)] = &[
    (
        "kotlin/collections/ArrayList",
        StandardCollectionImplementation::List,
    ),
    (
        "kotlin/collections/HashMap",
        StandardCollectionImplementation::Map,
    ),
    (
        "kotlin/collections/LinkedHashMap",
        StandardCollectionImplementation::Map,
    ),
    (
        "kotlin/collections/HashSet",
        StandardCollectionImplementation::Set,
    ),
    (
        "kotlin/collections/LinkedHashSet",
        StandardCollectionImplementation::Set,
    ),
];

pub(super) fn standard_collection_implementation(
    internal: TypeName,
) -> Option<StandardCollectionImplementation> {
    RUNTIME_COLLECTIONS
        .iter()
        .find(|(name, _)| is_identity(internal, &[name]))
        .map(|&(_, implementation)| implementation)
}

/// Whether a collection the runtime makes is an instance of `class`.
pub(super) fn has_runtime_collections(
    classifiers: &dyn BackendClassifierSource,
    class: TypeName,
) -> bool {
    RUNTIME_COLLECTIONS
        .iter()
        .any(|(name, _)| classifiers.is_subclassifier(krusty::types::type_name(name), class))
}

pub(super) fn is_read_only_property(internal: TypeName) -> bool {
    is_identity(internal, &["kotlin/properties/ReadOnlyProperty"])
}

pub(super) fn is_pair(internal: TypeName) -> bool {
    is_identity(internal, &["kotlin/Pair"])
}

pub(super) fn is_indexed_value(internal: TypeName) -> bool {
    is_identity(internal, &["kotlin/collections/IndexedValue"])
}

pub(super) fn is_closed_range(internal: TypeName) -> bool {
    is_identity(internal, &["kotlin/ranges/ClosedRange"])
}

pub(super) fn integral_range_element(internal: TypeName) -> Option<IntegralRangeElement> {
    Some(
        if is_identity(
            internal,
            &["kotlin/ranges/IntRange", "kotlin/ranges/IntProgression"],
        ) {
            IntegralRangeElement::Int
        } else if is_identity(
            internal,
            &["kotlin/ranges/LongRange", "kotlin/ranges/LongProgression"],
        ) {
            IntegralRangeElement::Long
        } else if is_identity(
            internal,
            &["kotlin/ranges/CharRange", "kotlin/ranges/CharProgression"],
        ) {
            IntegralRangeElement::Char
        } else if is_identity(
            internal,
            &["kotlin/ranges/UIntRange", "kotlin/ranges/UIntProgression"],
        ) {
            IntegralRangeElement::UInt
        } else if is_identity(
            internal,
            &["kotlin/ranges/ULongRange", "kotlin/ranges/ULongProgression"],
        ) {
            IntegralRangeElement::ULong
        } else {
            return None;
        },
    )
}

pub(super) fn is_integral_range_iterator(internal: TypeName) -> bool {
    is_identity(
        internal,
        &[
            "kotlin/collections/IntIterator",
            "kotlin/collections/LongIterator",
            "kotlin/collections/CharIterator",
            "kotlin/collections/UIntIterator",
            "kotlin/collections/ULongIterator",
        ],
    )
}

pub(super) fn is_number(internal: TypeName) -> bool {
    is_identity(internal, &["kotlin/Number"])
}

/// Each library classifier whose instances the runtime makes, with the runtime descriptor that
/// stands for it. One table: a check against the classifier, a class's membership in it, and a
/// class's superclass of it all name the same descriptor. `runtime_rows_name_their_declarations`
/// authenticates every row against the runtime's own definition of its descriptor.
const RUNTIME_PROVIDED: &[(&str, &str)] = &[
    ("kotlin/Comparable", "kt_type_comparable"),
    ("kotlin/Enum", "kt_type_enum"),
    (
        "kotlin/collections/BooleanIterator",
        "kt_type_boolean_iterator",
    ),
    ("kotlin/collections/ByteIterator", "kt_type_byte_iterator"),
    ("kotlin/collections/IntIterator", "kt_type_int_iterator"),
    ("kotlin/collections/LongIterator", "kt_type_long_iterator"),
    ("kotlin/collections/CharIterator", "kt_type_char_iterator"),
    ("kotlin/ranges/LongRange", "kt_type_long_range"),
    ("kotlin/ranges/CharRange", "kt_type_char_range"),
    ("kotlin/ranges/UIntRange", "kt_type_uint_range"),
    ("kotlin/ranges/ULongRange", "kt_type_ulong_range"),
    ("kotlin/collections/ShortIterator", "kt_type_short_iterator"),
    ("kotlin/collections/FloatIterator", "kt_type_float_iterator"),
    (
        "kotlin/collections/DoubleIterator",
        "kt_type_double_iterator",
    ),
    ("kotlin/CharSequence", "kt_type_char_sequence"),
    ("kotlin/text/Appendable", "kt_type_appendable"),
    ("kotlin/text/StringBuilder", "kt_type_string_builder"),
    ("kotlin/collections/ArrayList", "kt_type_mutable_list"),
    ("kotlin/collections/HashMap", "kt_type_hash_map"),
    (
        "kotlin/collections/AbstractCollection",
        "kt_type_abstract_collection",
    ),
    (
        "kotlin/collections/AbstractMutableCollection",
        "kt_type_abstract_mutable_collection",
    ),
    (
        "kotlin/collections/AbstractMutableList",
        "kt_type_abstract_mutable_list",
    ),
    (
        "kotlin/collections/AbstractMutableSet",
        "kt_type_abstract_mutable_set",
    ),
    (
        "kotlin/collections/RandomAccess",
        "kt_type_random_access_interface",
    ),
    ("kotlin/collections/HashSet", "kt_type_hash_set"),
    ("kotlin/reflect/KClass", "kt_type_kclass"),
    ("kotlin/ranges/IntRange", "kt_type_int_range"),
    ("kotlin/ranges/ClosedRange", "kt_type_closed_range"),
    ("kotlin/enums/EnumEntries", "kt_type_enum_entries_interface"),
    ("kotlin/Pair", "kt_type_pair"),
    ("kotlin/collections/IndexedValue", "kt_type_indexed_value"),
    ("kotlin/ranges/IntProgression", "kt_type_int_progression"),
    ("kotlin/ranges/LongProgression", "kt_type_long_progression"),
    ("kotlin/ranges/CharProgression", "kt_type_char_progression"),
    ("kotlin/ranges/UIntProgression", "kt_type_uint_progression"),
    (
        "kotlin/ranges/ULongProgression",
        "kt_type_ulong_progression",
    ),
];

/// The classifiers the runtime names a descriptor for that no source can type-test or extend: the
/// runtime's own bookkeeping classes, and library classes that are internal or whose checks the
/// compiler settles without a descriptor. `every_named_runtime_descriptor_is_accounted_for` fails
/// for a descriptor that is neither in [`RUNTIME_PROVIDED`] nor here, so a new one is a decision.
#[cfg(test)]
const RUNTIME_ONLY: &[(&str, &str)] = &[
    (
        "kotlin.Any",
        "the erased bound: a check against it is always true",
    ),
    (
        "kotlin.Result",
        "a check against it goes through the box descriptor (a value class)",
    ),
    (
        "kotlin.Result.Failure",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.collections.AbstractList.IteratorImpl",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.collections.ArrayList.Itr",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.collections.EmptyIterator",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.collections.EmptyMap",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.collections.EmptySet",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.collections.IndexingIterable",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.collections.IndexingIterator",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.collections.SubList",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.enums.EnumEntriesList",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.native.internal.KTypeImplForTypeParametersWithRecursiveBounds",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.native.internal.KTypeParameterImpl",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlin.native.internal.NativePtr",
        "the runtime's address carrier, not a classifier a source checks",
    ),
    (
        "kotlin.reflect.KTypeImpl",
        "an internal class; no source can type-test or extend it",
    ),
    (
        "kotlinx.cinterop.CPointer",
        "a check against it goes through the box descriptor",
    ),
];

/// The runtime's own descriptor of a standard-library classifier whose instances the runtime makes.
///
/// Type identity at run time is one descriptor address per classifier, so a check against one of
/// these, and an implementor's membership in one, name the descriptor the runtime stamps on its
/// own objects. A nominal descriptor derived from the declaration is a second address for the same
/// classifier, and the runtime would have to join the two by comparing their names.
pub(super) fn runtime_provided_descriptor(internal: TypeName) -> Option<&'static str> {
    RUNTIME_PROVIDED
        .iter()
        .find_map(|(name, symbol)| is_identity(internal, &[name]).then_some(*symbol))
}

/// The runtime's descriptor of a scalar or `String` classifier named as a class, as a type
/// parameter's bound or a library signature names it: the boxed value carries the same one.
pub(super) fn runtime_scalar_descriptor(internal: TypeName) -> Option<&'static str> {
    const SCALARS: &[(&str, &str)] = &[
        ("kotlin/String", "kt_type_string"),
        ("kotlin/Boolean", "kt_type_boolean"),
        ("kotlin/Byte", "kt_type_byte"),
        ("kotlin/Short", "kt_type_short"),
        ("kotlin/Int", "kt_type_int"),
        ("kotlin/Long", "kt_type_long"),
        ("kotlin/Char", "kt_type_char"),
        ("kotlin/Float", "kt_type_float"),
        ("kotlin/Double", "kt_type_double"),
        ("kotlin/UByte", "kt_type_ubyte"),
        ("kotlin/UShort", "kt_type_ushort"),
        ("kotlin/UInt", "kt_type_uint"),
        ("kotlin/ULong", "kt_type_ulong"),
    ];
    SCALARS
        .iter()
        .find_map(|(name, symbol)| is_identity(internal, &[name]).then_some(*symbol))
}

pub(super) fn is_char_sequence(internal: TypeName) -> bool {
    is_identity(internal, &["kotlin/CharSequence"])
}

pub(super) fn is_string_builder(internal: TypeName) -> bool {
    is_identity(internal, &["kotlin/text/StringBuilder"])
}

/// The classes the runtime makes whose members runtime functions realize, each with the descriptor
/// its instances carry. An instance stands behind every interface its class implements, where no
/// class of the program recorded an implementation for a call through that interface to reach.
pub(super) fn runtime_member_classes() -> [(TypeName, &'static str); 2] {
    [
        (
            krusty::types::type_name("kotlin/text/StringBuilder"),
            "kt_type_string_builder",
        ),
        (
            krusty::types::type_name("kotlin/collections/HashMap$EntryRef"),
            "kt_type_map_entry_ref",
        ),
    ]
}

/// The descriptor and element representation of each integral range the runtime builds.
pub(super) const RUNTIME_INTEGRAL_RANGES: [(Ty, &str); 5] = [
    (Ty::Int, "kt_type_int_range"),
    (Ty::Long, "kt_type_long_range"),
    (Ty::Char, "kt_type_char_range"),
    (Ty::UInt, "kt_type_uint_range"),
    (Ty::ULong, "kt_type_ulong_range"),
];

/// Whether the runtime, not a library class body, lays out `internal`: the root class, `Unit`, the
/// companions of the built-in types, the bases a source class's layout extends (`Number` and the
/// throwables), the shared empty set, text, the arrays, the unsigned integers and the pointer classes (carried as the value
/// they wrap), the builder it constructs, the integral ranges and progressions, and the standard
/// collection implementations. A dependency body's call of such a member, or read of such an
/// object, is lowered here as a source one is.
pub(in super::super) fn represents_dependency_classifier(internal: TypeName) -> bool {
    super::super::super::intrinsics::is_any(internal)
        || internal == krusty::types::wk::unit()
        // Every enum constant is laid out with the runtime's `kotlin.Enum` base.
        || internal == krusty::types::wk::kotlin_enum()
        || super::super::super::intrinsics::builtin_companion(internal).is_some()
        || super::super::super::intrinsics::runtime_object(internal).is_some()
        || internal == krusty::types::wk::string()
        || is_char_sequence(internal)
        || is_string_builder(internal)
        || (Ty::obj_name(internal).is_array() && !Ty::obj_name(internal).is_unsigned_array())
        || Ty::obj_name(internal).is_unsigned()
        // The pointer classes, carried as the address they hold. Like every row of this table the
        // question is asked of a name alone, before any classifier facts exist; the lowering that
        // has them (`is_declared_address_class`) also requires the platform stdlib's declaration.
        || krusty::backend::address_carriers::is_address_class(internal)
        || super::super::super::intrinsics::throwable_descriptor(internal).is_some()
        // A base the runtime lays out a subclass of, such as `kotlin.Number`, is the runtime's.
        || super::super::super::classes::external_base(internal).is_some()
        || is_pair(internal)
        || is_indexed_value(internal)
        // A class literal is the runtime's own object (`kt_type_kclass`), with no interface table.
        || is_identity(internal, &["kotlin/reflect/KClass"])
        || integral_range_element(internal).is_some()
        || standard_collection_implementation(internal).is_some()
}

pub(super) fn is_sequence(internal: TypeName) -> bool {
    is_identity(internal, &["kotlin/sequences/Sequence"])
}

pub(super) fn standard_interface_descriptor(internal: TypeName) -> Option<&'static str> {
    Some(if internal == krusty::types::wk::function_root() {
        "kt_type_function"
    } else if is_identity(internal, &["kotlin/reflect/KCallable"]) {
        "kt_type_kcallable"
    } else if is_identity(internal, &["kotlin/reflect/KProperty"]) {
        "kt_type_kproperty"
    } else if is_identity(internal, &["kotlin/reflect/KProperty0"]) {
        "kt_type_kproperty0"
    } else if is_identity(internal, &["kotlin/reflect/KProperty1"]) {
        "kt_type_kproperty1"
    } else if is_identity(internal, &["kotlin/reflect/KProperty2"]) {
        "kt_type_kproperty2"
    } else if is_identity(internal, &["kotlin/reflect/KMutableProperty"]) {
        "kt_type_kmutable_property"
    } else if is_identity(internal, &["kotlin/reflect/KMutableProperty0"]) {
        "kt_type_kmutable_property0"
    } else if is_identity(internal, &["kotlin/reflect/KMutableProperty1"]) {
        "kt_type_kmutable_property1"
    } else if is_identity(internal, &["kotlin/reflect/KMutableProperty2"]) {
        "kt_type_kmutable_property2"
    } else {
        return None;
    })
}

/// The most specific mapped-collection role in a classifier's declared supertype graph.
///
/// Concrete JVM implementations do not carry Kotlin collection spellings of their own. Their
/// provider-normalized supertypes do carry these roles, so representation lowering follows that
/// graph instead of maintaining a second table of `ArrayList`/`HashMap`/… names.
pub(super) fn mapped_collection(
    classifiers: &dyn BackendClassifierSource,
    internal: TypeName,
) -> Option<MappedCollection> {
    fn rank(kind: CollectionKind) -> u8 {
        match kind {
            CollectionKind::MapEntry => 8,
            CollectionKind::Map => 7,
            CollectionKind::ListIterator => 6,
            CollectionKind::List | CollectionKind::Set => 5,
            CollectionKind::Collection => 4,
            CollectionKind::Iterator => 3,
            CollectionKind::Iterable => 2,
        }
    }

    let mut pending = vec![internal];
    let mut visited = krusty::fx_hash::HashSet::default();
    let mut selected = None;
    while let Some(classifier) = pending.pop() {
        if !visited.insert(classifier) {
            continue;
        }
        let Some(fact) = classifiers.classifier(classifier) else {
            continue;
        };
        if let Some(ClassifierRole::MappedCollection(collection)) = fact.role {
            if selected
                .is_none_or(|current: MappedCollection| rank(collection.kind) > rank(current.kind))
            {
                selected = Some(collection);
            }
        }
        pending.extend(fact.supertypes.iter().copied());
    }
    selected
}

/// What declares a selected collection member, by the declaration owner's OWN identity: a face of
/// a mapped collection interface its provider published a role on, one of the standard
/// implementations the runtime realizes, or a class one of those extends.
///
/// Unlike [`mapped_collection`], no supertype is consulted. A dependency subtype's own `size` or
/// `clear()` is ITS declaration, not the interface's, and the runtime's representation is not
/// behind it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CollectionDeclaration {
    Interface(MappedCollection),
    Implementation(StandardCollectionImplementation),
    /// `AbstractCollection`, which `ArrayList` has its `contains` from, at the collection it
    /// implements.
    Superclass(CollectionKind),
}

impl CollectionDeclaration {
    fn kind(self) -> CollectionKind {
        match self {
            Self::Interface(collection) => collection.kind,
            Self::Implementation(StandardCollectionImplementation::List) => CollectionKind::List,
            Self::Implementation(StandardCollectionImplementation::Set) => CollectionKind::Set,
            Self::Implementation(StandardCollectionImplementation::Map) => CollectionKind::Map,
            Self::Superclass(kind) => kind,
        }
    }

    /// A query member of one of `kinds`: declared on its read-only face, or by an implementation.
    pub(super) fn reads(self, kinds: &[CollectionKind]) -> bool {
        kinds.contains(&self.kind())
            && !matches!(
                self,
                Self::Interface(MappedCollection { mutable: true, .. })
            )
    }

    /// A mutating member of one of `kinds`: declared on its mutable face, or by an implementation.
    pub(super) fn mutates(self, kinds: &[CollectionKind]) -> bool {
        kinds.contains(&self.kind())
            && !matches!(
                self,
                Self::Interface(MappedCollection { mutable: false, .. })
            )
    }
}

pub(super) fn collection_declaration(
    classifiers: &dyn BackendClassifierSource,
    owner: TypeName,
) -> Option<CollectionDeclaration> {
    match classifiers.classifier(owner).and_then(|fact| fact.role) {
        Some(ClassifierRole::MappedCollection(collection)) => {
            Some(CollectionDeclaration::Interface(collection))
        }
        _ => standard_collection_implementation(owner)
            .map(CollectionDeclaration::Implementation)
            .or_else(|| {
                has_runtime_collections(classifiers, owner)
                    .then(|| mapped_collection(classifiers, owner))
                    .flatten()
                    .map(|collection| CollectionDeclaration::Superclass(collection.kind))
            }),
    }
}

/// The runtime collection shape reached by this classifier's declared supertype graph.
///
/// Looking through supertypes is necessary for concrete implementations, ranges, and primitive
/// iterators: providers publish the mapping on the collection interface declaration rather than
/// copying it onto every subtype.
pub(super) fn collection_shape(
    classifiers: &dyn BackendClassifierSource,
    internal: TypeName,
) -> Option<CollectionShape> {
    if is_sequence(internal) {
        return Some(CollectionShape::Sequence);
    }
    if internal == krusty::types::wk::string()
        || is_char_sequence(internal)
        || is_string_builder(internal)
    {
        return Some(CollectionShape::Text);
    }

    let collection = mapped_collection(classifiers, internal)?;
    Some(match collection.kind {
        CollectionKind::Iterator | CollectionKind::ListIterator => CollectionShape::Iterator,
        CollectionKind::Map => CollectionShape::Map,
        CollectionKind::MapEntry => CollectionShape::MapEntry,
        CollectionKind::Iterable
        | CollectionKind::Collection
        | CollectionKind::List
        | CollectionKind::Set => CollectionShape::Iterable,
    })
}

/// The runtime marker a type check against one of Kotlin's mapped collection interfaces tests:
/// every runtime collection and every class implementing the interface wears it. A mutable
/// interface has a marker of its own, which the runtime's growable collections wear and its
/// read-only ones do not, as Kotlin/Native's `listOf` answer is no `MutableList`.
///
/// Where the program asks for the JVM's behaviour
/// ([`krusty::kotlin_version::Quirk::ReadOnlyCollectionIsNoMutableCollection`] off), a mutable
/// interface is tested by its read-only interface's marker, which every runtime collection wears,
/// as the JVM's lists are `java.util.List`s.
pub(super) fn collection_check_descriptor(
    classifiers: &dyn BackendClassifierSource,
    internal: TypeName,
    read_only_is_no_mutable: bool,
) -> Option<&'static str> {
    match classifiers.classifier(internal)?.role? {
        ClassifierRole::MappedCollection(collection) if read_only_is_no_mutable => {
            mapped_collection_descriptor(collection)
        }
        ClassifierRole::MappedCollection(collection) => {
            mapped_collection_descriptor(MappedCollection {
                mutable: false,
                ..collection
            })
        }
        _ => None,
    }
}

/// The reflection marker a callable reference wears for its source arity.
pub(super) fn reflective_function_symbol(arity: usize, suspend: bool) -> Option<String> {
    (arity <= 22).then(|| {
        let family = if suspend {
            "ksuspend_function"
        } else {
            "kfunction"
        };
        format!("kt_type_{family}{arity}")
    })
}

/// The native runtime marker for a checked function role. Suspend markers use source arity;
/// function markers use the physical `FunctionN` arity.
pub(super) fn function_check_descriptor(role: TypeCheckRole) -> Option<&'static str> {
    const ARITIES: [&str; 23] = [
        "kt_type_function0",
        "kt_type_function1",
        "kt_type_function2",
        "kt_type_function3",
        "kt_type_function4",
        "kt_type_function5",
        "kt_type_function6",
        "kt_type_function7",
        "kt_type_function8",
        "kt_type_function9",
        "kt_type_function10",
        "kt_type_function11",
        "kt_type_function12",
        "kt_type_function13",
        "kt_type_function14",
        "kt_type_function15",
        "kt_type_function16",
        "kt_type_function17",
        "kt_type_function18",
        "kt_type_function19",
        "kt_type_function20",
        "kt_type_function21",
        "kt_type_function22",
    ];
    const SUSPEND_ARITIES: [&str; 23] = [
        "kt_type_suspend_function0",
        "kt_type_suspend_function1",
        "kt_type_suspend_function2",
        "kt_type_suspend_function3",
        "kt_type_suspend_function4",
        "kt_type_suspend_function5",
        "kt_type_suspend_function6",
        "kt_type_suspend_function7",
        "kt_type_suspend_function8",
        "kt_type_suspend_function9",
        "kt_type_suspend_function10",
        "kt_type_suspend_function11",
        "kt_type_suspend_function12",
        "kt_type_suspend_function13",
        "kt_type_suspend_function14",
        "kt_type_suspend_function15",
        "kt_type_suspend_function16",
        "kt_type_suspend_function17",
        "kt_type_suspend_function18",
        "kt_type_suspend_function19",
        "kt_type_suspend_function20",
        "kt_type_suspend_function21",
        "kt_type_suspend_function22",
    ];
    match role {
        TypeCheckRole::FunctionOfArity(arity) => ARITIES.get(usize::from(arity)).copied(),
        TypeCheckRole::SuspendFunctionOfArity(arity) => {
            SUSPEND_ARITIES.get(usize::from(arity)).copied()
        }
        TypeCheckRole::MutableCollection(_) => None,
    }
}

/// Runtime markers a class's checked function supertypes contribute to its descriptor.
///
/// [`IrClass::interfaces`](krusty::ir::IrClass::interfaces) contains nominal classifier identities,
/// while an arrow-written supertype remains a semantic [`Ty::Fun`]. Its checked role therefore
/// travels through [`IrClass::supertypes`](krusty::ir::IrClass::supertypes) instead. Native attaches
/// both the arity marker used by `is FunctionN` and the common marker used by `is Function`; it
/// never reconstructs either role from a classifier spelling.
pub(super) fn function_supertype_descriptors(
    roles: impl IntoIterator<Item = TypeCheckRole>,
) -> Vec<&'static str> {
    let mut descriptors = Vec::new();
    for role in roles {
        let (physical_arity, semantic_suspend_arity) = match role {
            TypeCheckRole::FunctionOfArity(arity) => (Some(arity), None),
            TypeCheckRole::SuspendFunctionOfArity(arity) => (arity.checked_add(1), Some(arity)),
            TypeCheckRole::MutableCollection(_) => continue,
        };
        if let Some(arity) = semantic_suspend_arity.and_then(|arity| {
            function_check_descriptor(TypeCheckRole::SuspendFunctionOfArity(arity))
        }) {
            if !descriptors.contains(&arity) {
                descriptors.push(arity);
            }
        }
        if let Some(arity) = physical_arity
            .and_then(|arity| function_check_descriptor(TypeCheckRole::FunctionOfArity(arity)))
        {
            if !descriptors.contains(&arity) {
                descriptors.push(arity);
            }
        }
        if !descriptors.contains(&"kt_type_function") {
            descriptors.push("kt_type_function");
        }
    }
    descriptors
}

/// Runtime marker descriptors contributed by one source class's checked interface graph.
///
/// Nominal dependency interfaces are flattened through backend classifier facts. Arrow-written
/// function supertypes have no nominal entry in [`krusty::ir::IrClass::interfaces`], so their
/// already-checked semantic roles are consumed from [`krusty::ir::IrClass::supertypes`].
pub(super) fn class_runtime_interface_descriptors(
    ir: &IrFile,
    classifiers: &dyn BackendClassifierSource,
    class: ClassId,
    local_interfaces: &[ClassId],
) -> Vec<&'static str> {
    // The interfaces a library superclass reaches (an enum's `kotlin.Enum` is a `Comparable`) are
    // implemented by the class as its own are.
    let inherited = classifiers.inherited_interfaces(ir.classes[class as usize].fq_name_id());
    let external_roots = ir.classes[class as usize]
        .interfaces
        .iter()
        .chain(
            local_interfaces
                .iter()
                .flat_map(|interface| ir.classes[*interface as usize].interfaces.iter()),
        )
        .chain(inherited)
        .filter(|interface| ir.class_id_by_name(*interface).is_none());
    let mut descriptors = runtime_interface_descriptors(classifiers, external_roots);
    let function_roles = std::iter::once(class)
        .chain(local_interfaces.iter().copied())
        .flat_map(|classifier| ir.classes[classifier as usize].supertypes.iter())
        .flat_map(|supertype| {
            ir.type_check_role(*supertype)
                .into_iter()
                .chain(ir.native_continuation_supertype_role(*supertype))
        });
    for descriptor in function_supertype_descriptors(function_roles) {
        if !descriptors.contains(&descriptor) {
            descriptors.push(descriptor);
        }
    }
    descriptors
}

/// Whether the runtime represents `internal` itself, as a function type or one of Kotlin's mapped
/// collection interfaces, so no nominal descriptor may stand for it: the runtime owns a marker for
/// it, and a library class or interface identified by its declaration alone is every other
/// classifier. The answer is the runtime's own marker tables, not a property of the fact.
pub(super) fn has_runtime_representation(
    classifiers: &dyn BackendClassifierSource,
    internal: TypeName,
) -> bool {
    internal != krusty::types::wk::function_root()
        && (function_type_descriptor(classifiers, internal).is_some()
            || collection_check_descriptor(classifiers, internal, false).is_some())
}

/// The physical FunctionN marker for a published function classifier. A suspend function's
/// physical carrier is Function(source arity + 1); semantic membership uses the separate marker
/// selected by `function_check_descriptor` at the `is`/`as?` boundary.
pub(super) fn function_type_descriptor(
    classifiers: &dyn BackendClassifierSource,
    internal: TypeName,
) -> Option<&'static str> {
    if internal == krusty::types::wk::function_root() {
        return Some("kt_type_function");
    }
    match classifiers.classifier(internal)?.role? {
        ClassifierRole::FunctionOfArity(arity) => {
            function_check_descriptor(TypeCheckRole::FunctionOfArity(arity))
        }
        ClassifierRole::SuspendFunctionOfArity(arity) => {
            arity.checked_add(1).and_then(|physical| {
                function_check_descriptor(TypeCheckRole::FunctionOfArity(physical))
            })
        }
        ClassifierRole::MappedCollection(_) | ClassifierRole::ExternalInterface => None,
    }
}

/// The runtime marker of one of Kotlin's mapped collection interfaces, or `None` where the runtime
/// has none of its own.
pub(super) fn mapped_collection_descriptor(collection: MappedCollection) -> Option<&'static str> {
    match collection.kind {
        CollectionKind::Iterator if collection.mutable => {
            Some("kt_type_mutable_iterator_interface")
        }
        CollectionKind::Iterator => Some("kt_type_iterator_interface"),
        CollectionKind::Iterable if collection.mutable => {
            Some("kt_type_mutable_iterable_interface")
        }
        CollectionKind::Iterable => Some("kt_type_iterable_interface"),
        CollectionKind::Collection if collection.mutable => {
            Some("kt_type_mutable_collection_interface")
        }
        CollectionKind::Collection => Some("kt_type_collection_interface"),
        CollectionKind::List if collection.mutable => Some("kt_type_mutable_list_interface"),
        CollectionKind::List => Some("kt_type_list_interface"),
        CollectionKind::Set if collection.mutable => Some("kt_type_mutable_set_interface"),
        CollectionKind::Set => Some("kt_type_set_interface"),
        CollectionKind::Map if collection.mutable => Some("kt_type_mutable_map_interface"),
        CollectionKind::Map => Some("kt_type_map_interface"),
        CollectionKind::MapEntry if collection.mutable => Some("kt_type_mutable_map_entry"),
        CollectionKind::MapEntry => Some("kt_type_map_entry"),
        CollectionKind::ListIterator if collection.mutable => {
            Some("kt_type_mutable_list_iterator_interface")
        }
        CollectionKind::ListIterator => Some("kt_type_list_iterator_interface"),
    }
}

/// Runtime marker descriptors for dependency interfaces in one class's declared interface graph.
///
/// Same-file interfaces have descriptors emitted from their own declarations. Dependency
/// interfaces instead name one of the runtime's representation markers. Follow the provider's
/// direct-supertype graph and flatten those markers here because `KType.interfaces` is deliberately
/// a flat table: `kt_is_instance` must not reopen a provider or recursively interpret interface
/// declarations at run time. The graph's resolved `kotlin.Function` identity contributes the
/// common function marker separately from the arity role on `FunctionN`.
fn runtime_interface_descriptors(
    classifiers: &dyn BackendClassifierSource,
    roots: impl IntoIterator<Item = TypeName>,
) -> Vec<&'static str> {
    fn descriptor(
        internal: TypeName,
        fact: &krusty::backend::BackendClassifierFact,
    ) -> Option<&'static str> {
        if !fact.is_interface() {
            return None;
        }
        match fact.role {
            Some(ClassifierRole::MappedCollection(collection)) => {
                mapped_collection_descriptor(collection)
            }
            Some(ClassifierRole::FunctionOfArity(arity)) => {
                function_check_descriptor(TypeCheckRole::FunctionOfArity(arity))
            }
            Some(ClassifierRole::SuspendFunctionOfArity(_) | ClassifierRole::ExternalInterface)
            | None => standard_interface_descriptor(internal),
        }
    }

    let mut pending = roots.into_iter().collect::<Vec<_>>();
    let mut visited = krusty::fx_hash::HashSet::default();
    let mut markers = Vec::new();
    while let Some(classifier) = pending.pop() {
        if !visited.insert(classifier) {
            continue;
        }
        let Some(fact) = classifiers.classifier(classifier) else {
            continue;
        };
        if let Some(marker) = descriptor(classifier, &fact) {
            if !markers.contains(&marker) {
                markers.push(marker);
            }
        }
        pending.extend(fact.supertypes.iter().copied());
    }
    markers
}

/// How many concrete classes of `ir` the instance tests of `arms` answer for: each arm and every
/// concrete class below it, since an instance test of a class also matches its subclasses.
fn classes_answered_by(ir: &IrFile, arms: &[ClassId]) -> usize {
    let answered_by_arm = |mut class: ClassId| loop {
        if arms.contains(&class) {
            return true;
        }
        let superclass = ir.classes[class as usize].superclass;
        match ir.class_id_by_name(superclass) {
            Some(next) if next != class => class = next,
            _ => return false,
        }
    };
    (0..ir.classes.len() as ClassId)
        .filter(|&id| {
            let class = &ir.classes[id as usize];
            !class.is_interface && !class.is_abstract && answered_by_arm(id)
        })
        .count()
}

/// See [`FileLowering::arms_answer_every_instance`].
fn arms_answer_every_instance(
    ir: &IrFile,
    arms: &[ClassId],
    source_implementors: &[TypeName],
) -> bool {
    let materialized = arms
        .iter()
        .filter(|&&class| !source_implementors.contains(&ir.classes[class as usize].fq_name))
        .count();
    classes_answered_by(ir, arms) == source_implementors.len() + materialized
}

impl<'a> FileLowering<'a> {
    pub(super) fn collection_shape(&self, internal: TypeName) -> Option<CollectionShape> {
        collection_shape(self.classifiers, internal)
    }

    pub(super) fn collection_shape_of(&self, ty: Ty) -> Option<CollectionShape> {
        if ty.non_null().is_array() {
            return Some(CollectionShape::Iterable);
        }
        self.collection_shape(ty.non_null().obj_internal()?)
    }

    pub(super) fn mapped_collection(&self, ty: Ty) -> Option<MappedCollection> {
        mapped_collection(self.classifiers, ty.non_null().obj_internal()?)
    }

    pub(super) fn standard_collection_implementation(
        &self,
        internal: TypeName,
    ) -> Option<StandardCollectionImplementation> {
        standard_collection_implementation(internal)
    }

    pub(super) fn iteration_shape_of(&self, ty: Ty) -> Option<CollectionShape> {
        if ty.non_null().is_array() {
            return Some(CollectionShape::Iterable);
        }
        let shape = self.collection_shape(ty.non_null().obj_internal()?)?;
        (shape != CollectionShape::MapEntry).then_some(shape)
    }

    pub(super) fn collection_check_descriptor(&self, internal: TypeName) -> Option<&'static str> {
        collection_check_descriptor(
            self.classifiers,
            internal,
            self.ir
                .reference
                .has(krusty::kotlin_version::Quirk::ReadOnlyCollectionIsNoMutableCollection),
        )
    }

    pub(super) fn function_type_descriptor(&self, internal: TypeName) -> Option<&'static str> {
        function_type_descriptor(self.classifiers, internal)
    }

    /// Every concrete class of this file that can stand behind `internal`.
    ///
    /// The class's own header is the source of truth. A body-local class and a class lowered from
    /// a dependency support unit are in this IR and name the interface they implement, and neither
    /// is in the classifier index (`classifier` declines a body-local name). Reading only that
    /// index drops them, and a member of the interface then has no arm.
    ///
    /// A class can also implement `internal` through a superclass this file does not declare:
    /// `ListQueue : Sized` implements `MutableCollection` when `Sized` does, and `Sized` is not an
    /// interface written on `ListQueue`. That superclass is someone else's declaration, so its
    /// frozen supertypes name the interface. A superclass this file does declare stays its own
    /// arm; the subclass is not a second one, because an instance test of the superclass already
    /// matches it. An abstract superclass is no arm, so its concrete subclasses are, through it:
    /// a dependency support unit's object literal extending a materialized abstract class.
    pub(super) fn implementors_of(&self, internal: TypeName) -> Vec<ClassId> {
        (0..self.ir.classes.len() as ClassId)
            .filter(|&id| {
                let class = &self.ir.classes[id as usize];
                !class.is_interface
                    && !class.is_abstract
                    && self.class_stands_behind(class, internal)
            })
            .collect()
    }

    /// Whether the instance tests of `arms` answer exactly the classes of this file that can be an
    /// instance of an interface: every class a source file of the module declares that implements
    /// it, and each class of a dependency this unit materializes that stands behind it. Such a
    /// class is an arm without being a source class of the module.
    pub(super) fn arms_answer_every_instance(
        &self,
        arms: &[ClassId],
        source_implementors: &[TypeName],
    ) -> bool {
        arms_answer_every_instance(self.ir, arms, source_implementors)
    }

    /// Whether a concrete class of this file can be an instance of `internal`.
    fn class_stands_behind(&self, class: &krusty::ir::IrClass, internal: TypeName) -> bool {
        let mut external_supertypes = Vec::new();
        for named in std::iter::once(class.superclass)
            .chain(class.interfaces.iter())
            .chain(
                class
                    .supertypes
                    .iter()
                    .copied()
                    .filter_map(Ty::obj_internal),
            )
        {
            if named == internal {
                return true;
            }
            match self.ir.class_id_by_name(named) {
                None => external_supertypes.push(named),
                // An abstract superclass is no arm of its own, so a concrete class stands behind
                // what it implements.
                Some(superclass) => {
                    let superclass = &self.ir.classes[superclass as usize];
                    if superclass.is_abstract
                        && !superclass.is_interface
                        && self.class_stands_behind(superclass, internal)
                    {
                        return true;
                    }
                }
            }
        }
        external_supertypes
            .into_iter()
            .any(|named| self.is_subclassifier(named, internal))
    }

    /// Whether the classifier `class` is `of` or has it among its supertypes, by the hierarchy
    /// the declarations froze.
    pub(super) fn is_subclassifier(&self, class: TypeName, of: TypeName) -> bool {
        let mut pending = vec![class];
        let mut visited = krusty::fx_hash::HashSet::default();
        while let Some(classifier) = pending.pop() {
            if classifier == of {
                return true;
            }
            if !visited.insert(classifier) {
                continue;
            }
            if let Some(fact) = self.classifiers.classifier(classifier) {
                pending.extend(fact.supertypes.iter().copied());
            }
        }
        false
    }

    pub(super) fn implements_dependency(&self, internal: TypeName) -> bool {
        self.implemented_dependencies.contains(&internal)
    }

    /// Record the program classes the runtime can walk and the collection shapes it cannot.
    pub(super) fn resolve_walkable_classes(&mut self) {
        for id in 0..self.ir.classes.len() as ClassId {
            let slots = self.walk_slots(id);
            let shape = if slots.length != 0 {
                Some(CollectionShape::Text)
            } else if slots.iterator != 0 {
                Some(CollectionShape::Iterable)
            } else if slots.has_next != 0 && slots.next != 0 {
                Some(CollectionShape::Iterator)
            } else {
                self.library_superclass_walk_shape(id)
            };
            if let Some(shape) = shape {
                let name = self.ir.classes[id as usize].fq_name;
                self.walkable_classes.insert(name, shape);
            }
        }
        let mut record = |owner: &TypeName, overridden: TypeName| {
            if self.walkable_classes.contains_key(owner) {
                return;
            }
            // An abstract class is never an object of its own: the concrete class below it that
            // answers the abstract members is the one the runtime walks, and it is judged by its
            // own overrides.
            if self
                .ir
                .class_id_by_name(*owner)
                .is_some_and(|id| self.ir.classes[id as usize].is_abstract)
            {
                return;
            }
            self.unwalkable_collections
                .extend(collection_shape(self.classifiers, overridden));
        };
        for (owner, edges) in &self.ir.function_overrides {
            for edge in edges {
                if matches!(
                    edge.overridden,
                    krusty::fir::ResolvedFunctionOverrideTarget::External(_)
                ) {
                    record(owner, edge.overridden_owner);
                }
            }
        }
        for (owner, edges) in &self.ir.property_overrides {
            for edge in edges {
                if matches!(
                    edge.overridden,
                    krusty::fir::ResolvedPropertyOverrideTarget::External(_)
                ) {
                    record(owner, edge.overridden_owner);
                }
            }
        }
    }

    /// The shape a class is walked as through the library class it extends: one this file does
    /// not declare, so its descriptor carries no thunk of its own, but whose own thunks the runtime
    /// reads through the superclass chain (`KT_WALK`). A library class answering for an iterable
    /// or an iterator walks its subclasses through their own `iterator()`, `hasNext` and `next`.
    fn library_superclass_walk_shape(&self, class: ClassId) -> Option<CollectionShape> {
        let mut at = class;
        while let Some(parent) = self.model.layout(at).superclass {
            at = parent;
        }
        let superclass = self.ir.classes[at as usize].superclass;
        if self.ir.class_id_by_name(superclass).is_some() {
            return None;
        }
        self.collection_shape(superclass)
            .filter(|shape| matches!(shape, CollectionShape::Iterable | CollectionShape::Iterator))
    }

    pub(super) fn walkable_shape(&self, ty: Ty) -> Option<CollectionShape> {
        let internal = ty.non_null().obj_internal()?;
        self.walkable_classes.get(&internal).copied()
    }

    /// Whether a class of this file could stand behind `ty` without the runtime being able to walk
    /// it. An array is a final classifier no class implements, so it never is one, whatever
    /// other collections the unit declares.
    pub(super) fn implements_unwalkable_collection_of(&self, ty: Ty) -> bool {
        if ty.non_null().is_array() {
            return false;
        }
        self.collection_shape_of(ty)
            .is_some_and(|shape| self.unwalkable_collections.contains(&shape))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::types::type_name;
    use std::sync::Arc;

    #[derive(Default)]
    struct Facts(krusty::fx_hash::HashMap<TypeName, Arc<krusty::backend::BackendClassifierFact>>);

    impl BackendClassifierSource for Facts {
        fn classifier(
            &self,
            classifier: TypeName,
        ) -> Option<Arc<krusty::backend::BackendClassifierFact>> {
            self.0.get(&classifier).cloned()
        }
    }

    fn interface_fact(
        supertypes: &[TypeName],
        role: Option<ClassifierRole>,
    ) -> Arc<krusty::backend::BackendClassifierFact> {
        Arc::new(krusty::backend::BackendClassifierFact {
            klib_identity: None,
            runtime_exception: None,
            declaration_name: None,
            access: krusty::libraries::ClassifierAccess::Public,
            is_kotlin: true,
            mapped_builtin: false,
            source: false,
            outer_instance: None,
            kind: krusty::libraries::TypeKind::Interface,
            is_abstract: true,
            is_extensible: true,
            supertypes: supertypes.into(),
            annotations: Box::new([]),
            own_type_parameter_count: 0,
            type_param_variances: Box::new([]),
            own_type_parameter_names: Box::default(),
            value_underlying: None,
            value_declaration: None,
            role,
            companion: None,
            enum_entries_accessor: None,
            creator_field_type: None,
            annotation_constructor: None,
        })
    }

    #[test]
    fn native_standard_library_implementations_require_exact_classifier_identities() {
        assert!(is_pair(type_name("kotlin/Pair")));
        assert!(!is_pair(type_name("sample/Pair")));
        assert_eq!(
            standard_collection_implementation(type_name("kotlin/collections/ArrayList")),
            Some(StandardCollectionImplementation::List)
        );
        assert_eq!(
            standard_collection_implementation(type_name("sample/ArrayList")),
            None
        );
        assert_eq!(
            integral_range_element(type_name("kotlin/ranges/UIntProgression")),
            Some(IntegralRangeElement::UInt)
        );
        assert_eq!(
            integral_range_element(type_name("sample/UIntProgression")),
            None
        );
    }

    /// The runtime's own definition of `symbol`: the quoted strings after its first definition.
    fn runtime_declared_name(sources: &[String], symbol: &str) -> Option<String> {
        for source in sources {
            let mut from = 0;
            while let Some(at) = source[from..].find(symbol) {
                let start = from + at;
                from = start + symbol.len();
                let before = source[..start].chars().last();
                let after = source[from..].chars().next();
                let token = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                // A use takes the descriptor's address; only its definition names it.
                if token(before) || token(after) || before == Some('&') {
                    continue;
                }
                let window = &source[from..(from + 200).min(source.len())];
                let quoted: Vec<&str> = window.split('"').skip(1).step_by(2).take(2).collect();
                match quoted.as_slice() {
                    [package, name] if package.ends_with('.') => {
                        return Some(format!("{package}{name}"));
                    }
                    [name, ..] if !name.contains(' ') && !name.is_empty() => {
                        return Some((*name).to_owned());
                    }
                    _ => {}
                }
            }
        }
        None
    }

    /// Why each marker without a [`RUNTIME_PROVIDED`] row, an interface route or a reflection route
    /// still has one descriptor address.
    const MARKER_REASONS: &[(&str, &str)] = &[(
        "kotlin.Number",
        "`is_number` names it ahead of the published layout of `kotlin.Number`",
    )];

    type ArityRoute = fn(u8) -> Option<String>;

    /// The arity families `KT_MARKER_TYPE` writes through a macro: the qualified name without the
    /// arity, and the descriptor a check of one arity is routed to.
    const MARKER_FAMILIES: &[(&str, ArityRoute)] = &[
        ("kotlin.Function", |arity| {
            function_check_descriptor(TypeCheckRole::FunctionOfArity(arity)).map(str::to_owned)
        }),
        ("kotlin.coroutines.SuspendFunction", |arity| {
            function_check_descriptor(TypeCheckRole::SuspendFunctionOfArity(arity))
                .map(str::to_owned)
        }),
        ("kotlin.reflect.KFunction", |arity| {
            reflective_function_symbol(usize::from(arity), false)
        }),
        ("kotlin.reflect.KSuspendFunction", |arity| {
            reflective_function_symbol(usize::from(arity), true)
        }),
    ];

    /// The descriptor symbol a check against the marker classifier `qualified` names, when that
    /// classifier is not looked up in [`RUNTIME_PROVIDED`].
    fn marker_route(qualified: &str) -> Option<&'static str> {
        let internal = type_name(&qualified.replace('.', "/"));
        standard_interface_descriptor(internal)
            .or_else(|| crate::intrinsics::reflection_types::reflection_type_descriptor(internal))
    }

    /// Every descriptor `KT_MARKER_TYPE` or `KT_REFLECT_TYPE` defines in `source` that neither a
    /// row nor a route nor a stated reason accounts for.
    fn unaccounted_markers(source: &str) -> Vec<String> {
        let mut unaccounted = Vec::new();
        for (marker, implied_package) in [
            ("KT_MARKER_TYPE(", None),
            ("KT_REFLECT_TYPE(", Some("kotlin.reflect.")),
        ] {
            for (at, _) in source.match_indices(marker) {
                let Some((symbol, rest)) = source[at + marker.len()..].split_once(',') else {
                    continue;
                };
                let rest = rest.trim_start();
                let (package, rest) = match implied_package {
                    Some(package) => (package, rest),
                    None => {
                        // A macro's own parameter list writes no literal.
                        let Some((package, rest)) =
                            rest.strip_prefix('"').and_then(|text| text.split_once('"'))
                        else {
                            continue;
                        };
                        let Some(rest) = rest.trim_start().strip_prefix(',') else {
                            continue;
                        };
                        (package, rest.trim_start())
                    }
                };
                let Some((name, rest)) =
                    rest.strip_prefix('"').and_then(|text| text.split_once('"'))
                else {
                    continue;
                };
                let qualified = format!("{package}{name}");
                let symbol = symbol.trim();
                let accounted = if rest.trim_start().starts_with('#') {
                    let prefix = symbol.strip_suffix("##arity");
                    MARKER_FAMILIES.iter().any(|(family, route)| {
                        *family == qualified
                            && (0..=22).all(|arity| {
                                route(arity) == prefix.map(|prefix| format!("{prefix}{arity}"))
                            })
                    })
                } else {
                    RUNTIME_PROVIDED.iter().any(|(identity, row)| {
                        identity.replace('/', ".") == qualified && *row == symbol
                    }) || marker_route(&qualified) == Some(symbol)
                        || MARKER_REASONS
                            .iter()
                            .any(|(identity, _)| *identity == qualified)
                };
                if !accounted {
                    unaccounted.push(format!("{qualified} ({symbol})"));
                }
            }
        }
        unaccounted
    }

    #[test]
    fn a_marker_without_a_row_is_reported() {
        let source = r#"
#define KT_MARKER_TYPE(identifier, package, simple)
KT_MARKER_TYPE(kt_type_appendable, "kotlin.text.", "Appendable")
KT_MARKER_TYPE(kt_type_unlisted, "kotlin.", "Unlisted")
KT_REFLECT_TYPE(kt_type_kunlisted, "KUnlisted")
    KT_MARKER_TYPE(kt_type_unlisted##arity, "kotlin.", "Unlisted" #arity)
"#;
        assert_eq!(
            unaccounted_markers(source),
            [
                "kotlin.Unlisted (kt_type_unlisted)",
                "kotlin.Unlisted (kt_type_unlisted##arity)",
                "kotlin.reflect.KUnlisted (kt_type_kunlisted)",
            ]
        );
    }

    #[test]
    fn every_named_runtime_descriptor_is_accounted_for() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime");
        let mut unaccounted = Vec::new();
        for entry in std::fs::read_dir(directory).expect("read the runtime sources") {
            let path = entry.expect("a runtime entry").path();
            if !path.extension().is_some_and(|extension| extension == "c") {
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("read a runtime source");
            unaccounted.extend(unaccounted_markers(&source));
            for marker in ["KT_NAMED(", "KT_RANGE_TYPE("] {
                for (at, _) in source.match_indices(marker) {
                    let mut rest = &source[at + marker.len()..];
                    if marker == "KT_RANGE_TYPE(" {
                        // The first argument is the descriptor's own identifier.
                        let Some((_, after)) = rest.split_once(',') else {
                            continue;
                        };
                        rest = after;
                    }
                    // Only a call that writes both names as literals: `"package.", "Simple"`.
                    let literals = |text: &str| -> Option<(String, String)> {
                        let text = text.trim_start().strip_prefix('"')?;
                        let (package, text) = text.split_once('"')?;
                        let text = text.trim_start().strip_prefix(',')?;
                        let text = text.trim_start().strip_prefix('"')?;
                        let (name, _) = text.split_once('"')?;
                        (package.ends_with('.') && !name.is_empty())
                            .then(|| (package.to_owned(), name.to_owned()))
                    };
                    let Some((package, name)) = literals(rest) else {
                        continue;
                    };
                    let qualified = format!("{package}{name}");
                    let provided = RUNTIME_PROVIDED
                        .iter()
                        .any(|(identity, _)| identity.replace('/', ".") == qualified);
                    if !provided
                        && !RUNTIME_ONLY
                            .iter()
                            .any(|(identity, _)| *identity == qualified)
                    {
                        unaccounted.push(qualified);
                    }
                }
            }
        }
        unaccounted.sort();
        unaccounted.dedup();
        assert!(
            unaccounted.is_empty(),
            "runtime descriptors with neither a RUNTIME_PROVIDED row nor a RUNTIME_ONLY reason: {unaccounted:?}"
        );
    }

    #[test]
    fn runtime_rows_name_their_declarations() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime");
        let sources: Vec<String> = std::fs::read_dir(directory)
            .expect("read the runtime sources")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "c"))
            .map(|path| std::fs::read_to_string(path).expect("read a runtime source"))
            .collect();
        for (identity, symbol) in RUNTIME_PROVIDED {
            let declared = runtime_declared_name(&sources, symbol)
                .unwrap_or_else(|| panic!("the runtime defines no descriptor `{symbol}`"));
            let expected = identity.replace('/', ".");
            assert!(
                expected == declared || expected.ends_with(&format!(".{declared}")),
                "`{symbol}` is the runtime's `{declared}`, but the table says it stands for `{expected}`"
            );
        }
    }

    #[test]
    fn native_interface_markers_require_exact_classifier_identities() {
        assert_eq!(
            standard_interface_descriptor(krusty::types::wk::function_root()),
            Some("kt_type_function")
        );
        assert_eq!(
            standard_interface_descriptor(type_name("sample/Function")),
            None
        );
        assert_eq!(
            standard_interface_descriptor(type_name("kotlin/reflect/KProperty1")),
            Some("kt_type_kproperty1")
        );
        assert_eq!(
            standard_interface_descriptor(type_name("sample/KProperty1")),
            None
        );
    }

    #[test]
    fn native_function_check_markers_follow_runtime_role_limits() {
        assert_eq!(
            function_check_descriptor(TypeCheckRole::FunctionOfArity(0)),
            Some("kt_type_function0")
        );
        assert_eq!(
            function_check_descriptor(TypeCheckRole::FunctionOfArity(22)),
            Some("kt_type_function22")
        );
        assert_eq!(
            function_check_descriptor(TypeCheckRole::FunctionOfArity(23)),
            None
        );
        assert_eq!(
            function_check_descriptor(TypeCheckRole::SuspendFunctionOfArity(0)),
            Some("kt_type_suspend_function0")
        );
        assert_eq!(
            function_check_descriptor(TypeCheckRole::SuspendFunctionOfArity(22)),
            Some("kt_type_suspend_function22")
        );
        assert_eq!(
            function_supertype_descriptors([TypeCheckRole::SuspendFunctionOfArity(0)]),
            vec![
                "kt_type_suspend_function0",
                "kt_type_function1",
                "kt_type_function"
            ]
        );
    }

    #[test]
    fn suspend_classifier_keeps_physical_function_marker_separate_from_membership() {
        let suspend_zero = type_name("kotlin/coroutines/SuspendFunction0");
        let mut facts = Facts::default();
        facts.0.insert(
            suspend_zero,
            interface_fact(&[], Some(ClassifierRole::SuspendFunctionOfArity(0))),
        );
        assert_eq!(
            function_type_descriptor(&facts, suspend_zero),
            Some("kt_type_function1")
        );
        assert_eq!(
            function_check_descriptor(TypeCheckRole::SuspendFunctionOfArity(0)),
            Some("kt_type_suspend_function0")
        );
    }

    #[test]
    fn dependency_function_graph_contributes_arity_and_common_markers() {
        let external = type_name("sample/ExternalFn");
        let function1 = type_name("kotlin/Function1");
        let function = krusty::types::wk::function_root();
        let mut facts = Facts::default();
        facts.0.insert(external, interface_fact(&[function1], None));
        facts.0.insert(
            function1,
            interface_fact(&[function], Some(ClassifierRole::FunctionOfArity(1))),
        );
        facts.0.insert(function, interface_fact(&[], None));

        assert_eq!(
            runtime_interface_descriptors(&facts, [external]),
            vec!["kt_type_function1", "kt_type_function"]
        );
    }

    #[test]
    fn checked_function_supertypes_contribute_physical_arity_and_common_markers() {
        assert_eq!(
            function_supertype_descriptors([
                TypeCheckRole::FunctionOfArity(1),
                TypeCheckRole::FunctionOfArity(1),
                TypeCheckRole::SuspendFunctionOfArity(1),
            ]),
            vec![
                "kt_type_function1",
                "kt_type_function",
                "kt_type_suspend_function1",
                "kt_type_function2"
            ]
        );
    }

    /// A unit holds a class of its own module that implements a range interface and a class of the
    /// dependency that unit materializes (`ClosedDoubleRange`, which a source class never
    /// subclasses), both behind that interface: the arms answer the first as a source implementor
    /// and the second as a materialized one. Counting only source classes against the classes the
    /// arms answer made every read of `start` through that interface decline.
    #[test]
    fn arms_answer_a_materialized_dependency_class_beside_the_source_implementors() {
        let source = type_name("sample/SourceRange");
        let materialized = type_name("fixture/MaterializedRange");
        let mut ir = IrFile::default();
        let source_class = ir.add_class(krusty::ir::IrClass::synthetic(source));
        let materialized_class = ir.add_class(krusty::ir::IrClass::synthetic(materialized));
        assert!(arms_answer_every_instance(
            &ir,
            &[source_class, materialized_class],
            &[source]
        ));
        // A source implementor no arm answers is still refused.
        assert!(!arms_answer_every_instance(
            &ir,
            &[materialized_class],
            &[source]
        ));
        // Counting the arms' classes against the source implementors alone, as the check did,
        // refuses the materialized class.
        assert_eq!(
            classes_answered_by(&ir, &[source_class, materialized_class]),
            2
        );
    }
}
