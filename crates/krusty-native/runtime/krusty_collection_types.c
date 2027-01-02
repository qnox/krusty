/* krusty native runtime: type descriptors of lists, list iterators and collection interfaces.

   Defined in a translation unit of its own so `krusty_collections.c` keeps only the list and
   walk implementations. */
#include "krusty_internal.h"

static const uint32_t kt_list_offsets[] = {offsetof(KList, elements)};
static const uint32_t kt_mutable_list_offsets[] = {offsetof(KMutableList, elements)};
static const uint32_t kt_sub_list_offsets[] = {offsetof(KSubList, parent)};
static const uint32_t kt_list_iterator_offsets[] = {offsetof(KListIterator, list)};

/* The collection interfaces, as an `is` names them. None has instances of its own, exactly like
   `Number` and the function markers; each lists its own bases, flattened. */
#define KT_INTERFACE(identifier, simple, bases)                                                    \
    const KType identifier = {KT_NAMED("kotlin.collections.", simple),                             \
                              .instance_size = sizeof(KObjectHeader),                              \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_any_vtable,                                             \
                              .vtable_length = 3,                                                  \
                              .interfaces = bases,                                                 \
                              .interface_count = sizeof(bases) / sizeof((bases)[0])};

#define KT_ROOT_INTERFACE(identifier, simple)                                                      \
    const KType identifier = {KT_NAMED("kotlin.collections.", simple),                             \
                              .instance_size = sizeof(KObjectHeader),                              \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_any_vtable,                                             \
                              .vtable_length = 3};

static const KType *const kt_iterable_bases[] = {&kt_type_iterable_interface};
static const KType *const kt_iterator_bases[] = {&kt_type_iterator_interface};
static const KType *const kt_mutable_list_iterator_bases[] = {
    &kt_type_list_iterator_interface, &kt_type_mutable_iterator_interface,
    &kt_type_iterator_interface};
static const KType *const kt_mutable_iterable_bases[] = {&kt_type_iterable_interface};
static const KType *const kt_collection_bases[] = {&kt_type_iterable_interface};
static const KType *const kt_mutable_collection_bases[] = {
    &kt_type_collection_interface, &kt_type_mutable_iterable_interface,
    &kt_type_iterable_interface};
static const KType *const kt_list_bases[] = {&kt_type_collection_interface,
                                             &kt_type_iterable_interface};
static const KType *const kt_mutable_list_bases[] = {
    &kt_type_list_interface, &kt_type_mutable_collection_interface, &kt_type_collection_interface,
    &kt_type_mutable_iterable_interface, &kt_type_iterable_interface};

KT_ROOT_INTERFACE(kt_type_iterator_interface, "Iterator")
KT_INTERFACE(kt_type_list_iterator_interface, "ListIterator", kt_iterator_bases)
KT_INTERFACE(kt_type_mutable_iterator_interface, "MutableIterator", kt_iterator_bases)
KT_INTERFACE(kt_type_mutable_list_iterator_interface, "MutableListIterator",
             kt_mutable_list_iterator_bases)
KT_ROOT_INTERFACE(kt_type_iterable_interface, "Iterable")
KT_INTERFACE(kt_type_mutable_iterable_interface, "MutableIterable", kt_mutable_iterable_bases)
KT_INTERFACE(kt_type_collection_interface, "Collection", kt_collection_bases)
KT_INTERFACE(kt_type_mutable_collection_interface, "MutableCollection",
             kt_mutable_collection_bases)
KT_INTERFACE(kt_type_list_interface, "List", kt_list_bases)
KT_INTERFACE(kt_type_mutable_list_interface, "MutableList", kt_mutable_list_bases)
KT_ROOT_INTERFACE(kt_type_random_access_interface, "RandomAccess")

#undef KT_INTERFACE
#undef KT_ROOT_INTERFACE

/* What each list class implements, transitively. The read-only list is not a `MutableList`, as
   Kotlin/Native's `listOf` answer is not; the growable one is every interface here. */
static const KType *const kt_list_interfaces[] = {
    &kt_type_list_interface, &kt_type_collection_interface, &kt_type_iterable_interface,
    &kt_type_random_access_interface};
static const KType *const kt_mutable_list_interfaces[] = {
    &kt_type_mutable_list_interface,     &kt_type_list_interface,
    &kt_type_mutable_collection_interface, &kt_type_collection_interface,
    &kt_type_mutable_iterable_interface, &kt_type_iterable_interface,
    &kt_type_random_access_interface};
static const KType *const kt_iterator_interfaces[] = {&kt_type_iterator_interface};
static const KType *const kt_list_iterator_interfaces[] = {&kt_type_list_iterator_interface,
                                                           &kt_type_iterator_interface};
static const KType *const kt_mutable_list_iterator_interfaces[] = {
    &kt_type_mutable_list_iterator_interface, &kt_type_list_iterator_interface,
    &kt_type_mutable_iterator_interface, &kt_type_iterator_interface};

/* Both read-only and growable lists share `equals`/`hashCode`/`toString`: Kotlin compares any two
   lists by their elements in order. */
static const kt_fn kt_list_vtable[] = {(kt_fn)kt_list_equals, (kt_fn)kt_list_hash_code,
                                       (kt_fn)kt_list_to_string};

static KT_ABSTRACT(kt_type_abstract_collection, "kotlin.collections.", "AbstractCollection",
                   &kt_type_any)
KT_ABSTRACT(kt_type_abstract_mutable_collection, "kotlin.collections.",
            "AbstractMutableCollection", &kt_type_abstract_collection)
static KT_ABSTRACT(kt_type_abstract_mutable_list, "kotlin.collections.", "AbstractMutableList",
                   &kt_type_abstract_mutable_collection)
/* The class of a list with elements that nothing can write, of its ranges, and of `E.entries`.
   See `kt_type_classless_list` for the lists that are not of it. */
static KT_ABSTRACT(kt_type_abstract_list, "kotlin.collections.", "AbstractList",
                   &kt_type_abstract_collection)

#define KT_LIST_TYPE(super_type)                                                                   \
    {KT_ANONYMOUS("kotlin.collections.List"),                                                      \
     .instance_size = sizeof(KList),                                                               \
     .reference_count = 1,                                                                         \
     .reference_offsets = kt_list_offsets,                                                         \
     .super = super_type,                                                                          \
     .vtable = kt_list_vtable,                                                                     \
     .vtable_length = 3,                                                                           \
     .interfaces = kt_list_interfaces,                                                             \
     .interface_count = sizeof(kt_list_interfaces) / sizeof(KType *)}
const KType kt_type_list = KT_LIST_TYPE(&kt_type_abstract_list);
/* The same list over an array the program still holds. No write goes through the list, but one to
   the array shows in it, so it is not its own snapshot. */
const KType kt_type_array_view_list = KT_LIST_TYPE(&kt_type_abstract_list);
/* `kt_type_list` but for the class it extends, which is none: the list with no elements, and
   `listOf(x)`, which kotlinc-native answers with an `ArrayList`. */
const KType kt_type_classless_list = KT_LIST_TYPE(&kt_type_any);
#undef KT_LIST_TYPE

/* `kotlin.enums.EnumEntries`, the interface `E.entries` is typed as. Like the collection
   interfaces it has no instances of its own, and lists its bases flattened. */
static const KType *const kt_enum_entries_bases[] = {
    &kt_type_list_interface, &kt_type_collection_interface, &kt_type_iterable_interface};
const KType kt_type_enum_entries_interface = {
    KT_NAMED("kotlin.enums.", "EnumEntries"),
    .instance_size = sizeof(KObjectHeader),
    .super = &kt_type_any,
    .vtable = kt_any_vtable,
    .vtable_length = 3,
    .interfaces = kt_enum_entries_bases,
    .interface_count = sizeof(kt_enum_entries_bases) / sizeof(KType *)};

/* `E.entries`: the same read-only list over an array of the constants, under the class
   Kotlin/Native's `enumEntries(values)` answers, and an `EnumEntries` besides every interface
   `listOf`'s list is. */
static const KType *const kt_enum_entries_interfaces[] = {
    &kt_type_enum_entries_interface, &kt_type_list_interface, &kt_type_collection_interface,
    &kt_type_iterable_interface, &kt_type_random_access_interface};
const KType kt_type_enum_entries = {
    KT_NAMED("kotlin.enums.", "EnumEntriesList"),
    .instance_size = sizeof(KList),
    .reference_count = 1,
    .reference_offsets = kt_list_offsets,
    .super = &kt_type_abstract_list,
    .vtable = kt_list_vtable,
    .vtable_length = 3,
    .interfaces = kt_enum_entries_interfaces,
    .interface_count = sizeof(kt_enum_entries_interfaces) / sizeof(KType *)};

const KType kt_type_mutable_list = {
    KT_NAMED("kotlin.collections.", "ArrayList"),
    .instance_size = sizeof(KMutableList),
    .reference_count = 1,
    .reference_offsets = kt_mutable_list_offsets,
    .super = &kt_type_abstract_mutable_list,
    .vtable = kt_list_vtable,
    .vtable_length = 3,
    .interfaces = kt_mutable_list_interfaces,
    .interface_count = sizeof(kt_mutable_list_interfaces) / sizeof(KType *)};

#define KT_SUB_LIST_TYPE(super_type, ifaces)                                                       \
    {KT_NAMED("kotlin.collections.", "SubList"),                                                   \
     .instance_size = sizeof(KSubList),                                                            \
     .reference_count = 1,                                                                         \
     .reference_offsets = kt_sub_list_offsets,                                                     \
     .super = super_type,                                                                          \
     .vtable = kt_list_vtable,                                                                     \
     .vtable_length = 3,                                                                           \
     .interfaces = ifaces,                                                                         \
     .interface_count = sizeof(ifaces) / sizeof(KType *),                                          \
     .collection_size = kt_sub_list_collection_size}
const KType kt_type_sub_list = KT_SUB_LIST_TYPE(&kt_type_abstract_list, kt_list_interfaces);
/* A range of a list of no class is of no class either. */
const KType kt_type_classless_sub_list = KT_SUB_LIST_TYPE(&kt_type_any, kt_list_interfaces);
/* A view of a growable list is also a `MutableList`, which the interface inventory says so that
   `is` and `as` agree with the mutators it answers. */
const KType kt_type_mutable_sub_list =
    KT_SUB_LIST_TYPE(&kt_type_abstract_mutable_list, kt_mutable_list_interfaces);
#undef KT_SUB_LIST_TYPE

/* An iterator answers `kotlin.Any`'s three members by identity, as Kotlin's own iterators do. Its
   class is Kotlin/Native's: a read-only list's is the anonymous iterator `Array.asList` answers
   (`listOf(a, b)` is `a, b` as a list), a growable one's `ArrayList`'s nested `Itr`. */
#define KT_LIST_ITERATOR_TYPE(bases)                                                               \
    .instance_size = sizeof(KListIterator), .reference_count = 1,                                  \
    .reference_offsets = kt_list_iterator_offsets, .super = &kt_type_any, .vtable = kt_any_vtable, \
    .vtable_length = 3, .interfaces = bases, .interface_count = sizeof(bases) / sizeof(KType *)
/* In one array, so that generated code tells a list's iterator from every other one by a single
   range check over the descriptor's address: it steps such an iterator itself (see
   `codegen/lower/list_reads.rs`). */
const KType kt_list_iterator_types[KT_LIST_ITERATOR_TYPE_COUNT] = {
    [KT_LIST_ITERATOR] = {KT_ANONYMOUS("kotlin.collections.Iterator"),
                          KT_LIST_ITERATOR_TYPE(kt_iterator_interfaces)},
    /* `ArrayList.iterator()` and `listIterator()` answer the same `Itr`, which is a
       `ListIterator`. */
    [KT_ARRAY_LIST_ITERATOR] = {KT_NAMED("kotlin.collections.ArrayList.", "Itr"),
                                KT_LIST_ITERATOR_TYPE(kt_mutable_list_iterator_interfaces)},
    /* The `listIterator()` of a read-only list, which is a `ListIterator` and not a mutable
       one. */
    [KT_READ_ONLY_LIST_ITERATOR] = {KT_ANONYMOUS("kotlin.collections.ListIterator"),
                                    KT_LIST_ITERATOR_TYPE(kt_list_iterator_interfaces)},
    /* `EnumEntriesList` is an `AbstractList`, and its iterator is that class's own. */
    [KT_ABSTRACT_LIST_ITERATOR] = {KT_NAMED("kotlin.collections.AbstractList.", "IteratorImpl"),
                                   KT_LIST_ITERATOR_TYPE(kt_iterator_interfaces)},
};
#undef KT_LIST_ITERATOR_TYPE

/* The layout generated code reads when it steps a list's iterator. */
_Static_assert(offsetof(KListIterator, list) == 8, "KListIterator.list moved");
_Static_assert(offsetof(KListIterator, at) == 16, "KListIterator.at moved");
_Static_assert(offsetof(KListIterator, modifications) == 20, "KListIterator.modifications moved");
_Static_assert(offsetof(KListIterator, last) == 24, "KListIterator.last moved");
_Static_assert(offsetof(KList, elements) == 8, "KList.elements moved");
_Static_assert(offsetof(KMutableList, elements) == 8, "KMutableList.elements moved");
_Static_assert(offsetof(KMutableList, size) == 16, "KMutableList.size moved");
_Static_assert(offsetof(KMutableList, modifications) == 20, "KMutableList.modifications moved");
_Static_assert(offsetof(KArray, length) == 8, "KArray.length moved");
_Static_assert(sizeof(KArray) == 16, "an array's elements moved");
_Static_assert(offsetof(struct KObject, as.int_value) == 8, "a boxed Int's value moved");
