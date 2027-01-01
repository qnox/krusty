/* krusty native runtime: lists, and how anything is walked.

   The collection half of the runtime, in a translation unit of its own so that neither half grows
   past what one file should hold. It shares the object layout and the few helpers both halves use
   through `krusty_internal.h`; everything else it reaches is the public contract in
   `krusty_rt.h`. */
#include "krusty_internal.h"

/* ---- lists --------------------------------------------------------------------------------- */

/* `listOf(...)` as a VALUE. The elements are an ordinary `Array<T>` the list holds, which is what
   Kotlin's own `listOf(vararg)` does with the array a vararg call already built -- so the elements
   are traced by the collector through the array it already knows how to trace, and the list itself
   has exactly one reference field.

   The list is IMMUTABLE, which is what makes sharing the vararg array sound: nothing a program can
   write through reaches it. `MutableList` is not this type and is not realized here. */
static const uint32_t kt_list_offsets[] = {offsetof(KList, elements)};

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

static kt_boolean kt_list_equals(KRef self, KRef other);
static kt_int kt_list_hash_code(KRef self);
static KRef kt_list_to_string(KRef self);

static const kt_fn kt_list_vtable[] = {(kt_fn)kt_list_equals, (kt_fn)kt_list_hash_code,
                                       (kt_fn)kt_list_to_string};

#define KT_LIST_TYPE                                                                               \
    {KT_ANONYMOUS("kotlin.collections.List"),                                                      \
     .instance_size = sizeof(KList),                                                               \
     .reference_count = 1,                                                                         \
     .reference_offsets = kt_list_offsets,                                                         \
     .super = &kt_type_any,                                                                        \
     .vtable = kt_list_vtable,                                                                     \
     .vtable_length = 3,                                                                           \
     .interfaces = kt_list_interfaces,                                                             \
     .interface_count = sizeof(kt_list_interfaces) / sizeof(KType *)}
const KType kt_type_list = KT_LIST_TYPE;
/* The same list over an array the program still holds. No write goes through the list, but one to
   the array shows in it, so it is not its own snapshot. */
static const KType kt_type_array_view_list = KT_LIST_TYPE;

/* Either class of `listOf`'s list, whoever else holds its array. */
static kt_boolean kt_is_list_of(KRef value) {
    return value->header.type == &kt_type_list || value->header.type == &kt_type_array_view_list;
}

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
static const KType kt_type_enum_entries = {
    KT_NAMED("kotlin.enums.", "EnumEntriesList"),
    .instance_size = sizeof(KList),
    .reference_count = 1,
    .reference_offsets = kt_list_offsets,
    .super = &kt_type_any,
    .vtable = kt_list_vtable,
    .vtable_length = 3,
    .interfaces = kt_enum_entries_interfaces,
    .interface_count = sizeof(kt_enum_entries_interfaces) / sizeof(KType *)};

/* Any class of the read-only list; each is a `KList` over an array that is every element. */
static kt_boolean kt_is_read_only_list(KRef value) {
    return value != NULL && (kt_is_list_of(value) || value->header.type == &kt_type_enum_entries);
}

/* ---- a growable list ------------------------------------------------------------------------

   `ArrayList`/`MutableList`. The same shape as `KList` with a SIZE beside the storage, because the
   two differ only in whether every slot of the backing array is an element: an immutable list's
   array IS its elements, a growable one's array is capacity and `size` says how much of it counts.

   Sharing the shape is what lets `kt_list_size`, `kt_list_get` and everything built on them —
   `indexOf`, `contains`, the iterator, a `for` loop — serve both. Each asks the DESCRIPTOR which
   it is holding rather than being written twice, and the iterator keeps working unchanged because
   the cursor it holds is an index and the bound it compares against is `kt_list_size`. */
typedef struct KMutableList {
    KObjectHeader header;
    KRef elements;
    kt_int size;
    /* Structural changes so far. An iterator records this when it is made and compares on every
       `next`, which is how a list notices being written through while it is being walked — Kotlin
       raises `ConcurrentModificationException` there, and the count is the only evidence: after
       `remove` the cursor and the size can agree again and nothing else would look wrong. Counted
       on the unsigned ring, as the JVM's `modCount` wraps: only equality is ever asked of it, and a
       signed count past `Int.MAX_VALUE` would be undefined. */
    uint32_t modifications;
    /* Set by `ArrayList.build()`, which ends `buildList`: Kotlin/Native's `isReadOnly`. The list is
       still an `ArrayList` and a `MutableList` to every type test, and each write refuses. */
    kt_boolean read_only;
} KMutableList;

static const uint32_t kt_mutable_list_offsets[] = {offsetof(KMutableList, elements)};

static kt_boolean kt_list_equals(KRef self, KRef other);
static kt_int kt_list_hash_code(KRef self);
static KRef kt_list_to_string(KRef self);

/* Its `equals`/`hashCode`/`toString` are the list ones: Kotlin compares any two lists by their
   elements in order, and a `List` is equal to a `MutableList` holding the same things. */
static const kt_fn kt_mutable_list_vtable[] = {(kt_fn)kt_list_equals, (kt_fn)kt_list_hash_code,
                                               (kt_fn)kt_list_to_string};

static KT_ABSTRACT(kt_type_abstract_collection, "kotlin.collections.", "AbstractCollection",
                   &kt_type_any)
KT_ABSTRACT(kt_type_abstract_mutable_collection, "kotlin.collections.",
            "AbstractMutableCollection", &kt_type_abstract_collection)
static KT_ABSTRACT(kt_type_abstract_mutable_list, "kotlin.collections.", "AbstractMutableList",
                   &kt_type_abstract_mutable_collection)

const KType kt_type_mutable_list = {
    KT_NAMED("kotlin.collections.", "ArrayList"),
    .instance_size = sizeof(KMutableList),
    .reference_count = 1,
    .reference_offsets = kt_mutable_list_offsets,
    .super = &kt_type_abstract_mutable_list,
    .vtable = kt_mutable_list_vtable,
    .vtable_length = 3,
    .interfaces = kt_mutable_list_interfaces,
    .interface_count = sizeof(kt_mutable_list_interfaces) / sizeof(KType *)};

kt_boolean kt_is_mutable_list(KRef value) {
    return value != NULL && value->header.type == &kt_type_mutable_list;
}

/* ---- a view of a list's range ----------------------------------------------------------------

   `List.subList(from, to)`. Kotlin answers a VIEW: the range reads the parent's elements as they
   are now, so a write through a growable parent's `set` shows in the range. The view holds its
   parent, not the parent's storage, because a growable list replaces its array when it grows;
   asking the parent for each element is what keeps reading the live one. Its size is the range's,
   fixed when it is made, and a structural change of a growable parent after that makes every later
   read raise `ConcurrentModificationException`, as `ArrayList.subList` does -- the range then names
   elements that are no longer where it said. A read-only parent never changes, so it records zero
   and nothing compares.

   A view of a growable list (or of a view of one) is writable, as `ArrayList.subList` is: a write
   through it lands in the parent at the range's offset, the range's size follows, and the range
   takes the parent's new shape so it stays valid. A view of a read-only list is read-only, like the
   list. Either face of `subList` reaches the same function, because what the view may do is the
   parent's to say, not the static type's. */
typedef struct KSubList {
    KObjectHeader header;
    KRef parent;
    kt_int offset;
    kt_int size;
    /* The parent's shape when the range last made or saw it, and the structural writes made
       through this range, which a walk of the range or a view of it compares as `modifications`
       is compared on a growable list. */
    uint32_t modifications;
    uint32_t version;
    kt_boolean writable;
} KSubList;

static const uint32_t kt_sub_list_offsets[] = {offsetof(KSubList, parent)};

/* Raw storage of a growable list: see the note above `kt_list_unraw`. A list's elements are
   numbers in an `IntArray` or a `LongArray` when every element is a boxed `Int` or `Long`. */
static inline kt_boolean kt_storage_is_raw_int(KRef elements) {
    return elements->header.type == &kt_type_int_array;
}

static inline kt_boolean kt_storage_is_raw_long(KRef elements) {
    return elements->header.type == &kt_type_long_array;
}

static inline kt_boolean kt_storage_is_raw(KRef elements) {
    return kt_storage_is_raw_int(elements) || kt_storage_is_raw_long(elements);
}

static inline kt_int *kt_ints_of(KRef array) { return (kt_int *)((KArray *)array + 1); }

static inline kt_long *kt_longs_of(KRef array) { return (kt_long *)((KArray *)array + 1); }

/* The array type of a storage array's own kind: growing or trimming keeps it. */
static inline const KType *kt_storage_type_of(KRef elements) {
    return kt_storage_is_raw_int(elements)    ? &kt_type_int_array
           : kt_storage_is_raw_long(elements) ? &kt_type_long_array
                                              : &kt_type_array;
}

/* The element a raw storage holds at `index`, boxed. */
static inline KRef kt_raw_element(KRef elements, kt_int index) {
    return kt_storage_is_raw_int(elements) ? kt_box_int(kt_ints_of(elements)[index])
                                           : kt_box_long(kt_longs_of(elements)[index]);
}

/* Whether `value` is the box kind this raw storage holds. */
static inline kt_boolean kt_raw_accepts(KRef elements, KRef value) {
    return value != NULL
           && value->header.type == (kt_storage_is_raw_int(elements) ? &kt_type_int : &kt_type_long);
}

static inline void kt_raw_store(KRef elements, kt_int index, KRef value) {
    if (kt_storage_is_raw_int(elements)) {
        kt_ints_of(elements)[index] = kt_unbox_int(value);
    } else {
        kt_longs_of(elements)[index] = kt_unbox_long(value);
    }
}

/* Move `count` raw numbers from `from` to `to` within one storage, as `memmove` would: the runtime
   has no libc to ask. */
static inline void kt_raw_move(KRef elements, kt_int to, kt_int from, kt_int count) {
    if (count <= 0 || to == from) {
        return;
    }
    kt_boolean ints = kt_storage_is_raw_int(elements);
    if (to < from) {
        for (kt_int at = 0; at < count; at++) {
            if (ints) {
                kt_ints_of(elements)[to + at] = kt_ints_of(elements)[from + at];
            } else {
                kt_longs_of(elements)[to + at] = kt_longs_of(elements)[from + at];
            }
        }
    } else {
        for (kt_int at = count - 1; at >= 0; at--) {
            if (ints) {
                kt_ints_of(elements)[to + at] = kt_ints_of(elements)[from + at];
            } else {
                kt_longs_of(elements)[to + at] = kt_longs_of(elements)[from + at];
            }
        }
    }
}

/* `kt_list_get` for a call site whose element type is `Int`: the number itself, so the site has
   no box to unbox. The answer is the unboxed element of whichever list this is, and an exception
   the read raised is the one that propagates. */
kt_int kt_list_get_int(KRef list, kt_int index) {
    if (kt_is_mutable_list(list)) {
        const KMutableList *growable = (const KMutableList *)list;
        if (index >= 0 && index < growable->size && kt_storage_is_raw_int(growable->elements)) {
            return kt_ints_of(growable->elements)[index];
        }
    }
    KRef element = kt_list_get(list, index);
    if (kt_pending_exception() != NULL) {
        return 0;
    }
    return kt_unbox_int(element);
}

/* `kt_list_get_int` for an element type of `Long`. */
kt_long kt_list_get_long(KRef list, kt_int index) {
    if (kt_is_mutable_list(list)) {
        const KMutableList *growable = (const KMutableList *)list;
        if (index >= 0 && index < growable->size && kt_storage_is_raw_long(growable->elements)) {
            return kt_longs_of(growable->elements)[index];
        }
    }
    KRef element = kt_list_get(list, index);
    if (kt_pending_exception() != NULL) {
        return 0;
    }
    return kt_unbox_long(element);
}

static kt_int kt_sub_list_collection_size(KRef self);

const KType kt_type_sub_list = {KT_NAMED("kotlin.collections.", "SubList"),
                                .instance_size = sizeof(KSubList),
                                .reference_count = 1,
                                .reference_offsets = kt_sub_list_offsets,
                                .super = &kt_type_any,
                                .vtable = kt_list_vtable,
                                .vtable_length = 3,
                                .interfaces = kt_list_interfaces,
                                .interface_count = sizeof(kt_list_interfaces) / sizeof(KType *),
                                .collection_size = kt_sub_list_collection_size};

/* A view of a growable list is also a `MutableList`, which the interface inventory says so that
   `is` and `as` agree with the mutators it answers. */
const KType kt_type_mutable_sub_list = {KT_NAMED("kotlin.collections.", "SubList"),
                                        .instance_size = sizeof(KSubList),
                                        .reference_count = 1,
                                        .reference_offsets = kt_sub_list_offsets,
                                        .super = &kt_type_abstract_mutable_list,
                                        .vtable = kt_list_vtable,
                                        .vtable_length = 3,
                                        .interfaces = kt_mutable_list_interfaces,
                                        .interface_count =
                                            sizeof(kt_mutable_list_interfaces) / sizeof(KType *),
                                        .collection_size = kt_sub_list_collection_size};

static kt_boolean kt_is_sub_list(KRef value) {
    return value != NULL && (value->header.type == &kt_type_sub_list ||
                             value->header.type == &kt_type_mutable_sub_list);
}

/* Any of the runtime's own lists: the two that hold storage and the view of a range of either. */
static kt_boolean kt_is_runtime_list(KRef value) {
    return kt_is_read_only_list(value) || kt_is_mutable_list(value) || kt_is_sub_list(value);
}

/* A list a write may reach: a growable list, or a view of one. */
static kt_boolean kt_is_writable_list(KRef value) {
    return kt_is_mutable_list(value) || (kt_is_sub_list(value) && ((const KSubList *)value)->writable);
}

/* A list's structural version: a growable list's modification count, a view's count of the writes
   made through it, and zero for a list nothing can change. A view of a list, an iterator of one
   and a view of a view each record it and compare it later. */
static uint32_t kt_list_version(KRef list) {
    if (kt_is_mutable_list(list)) {
        return ((const KMutableList *)list)->modifications;
    }
    return kt_is_sub_list(list) ? ((const KSubList *)list)->version : 0;
}

static uint32_t kt_shape_of(KRef parent) { return kt_list_version(parent); }

/* Whether the view's parent has changed shape since the view was made: the check every read of a
   view makes first. It raises and answers true when so. A view of a view asks the view above it
   first, so a change of the list at the root reaches every range taken from it. */
static kt_boolean kt_sub_list_is_stale(const KSubList *view) {
    if (kt_is_sub_list(view->parent) && kt_sub_list_is_stale((const KSubList *)view->parent)) {
        return true;
    }
    if (kt_shape_of(view->parent) != view->modifications) {
        kt_throw(kt_throwable_new(&kt_type_concurrent_modification_exception, NULL));
        return true;
    }
    return false;
}

/* The cursor an iterator holds is an INDEX, not a pointer: the collector may not move an object,
   but an index needs no such promise and reads the same whatever the list is. */
typedef struct KListIterator {
    KObjectHeader header;
    KRef list;
    kt_int at;
    /* The list's modification count when this iterator was made; see `KMutableList`. An immutable
       list never changes, so this stays zero and the comparison always holds. */
    uint32_t modifications;
    /* The index `next()` or `previous()` last answered, which `set` replaces; -1 before either. */
    kt_int last;
} KListIterator;

static const uint32_t kt_list_iterator_offsets[] = {offsetof(KListIterator, list)};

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

static kt_boolean kt_is_list_iterator(KRef value) {
    return value != NULL && value->header.type >= kt_list_iterator_types &&
           value->header.type < kt_list_iterator_types + KT_LIST_ITERATOR_TYPE_COUNT;
}

KRef kt_list_of(KRef elements) {
    /* The allocation can collect, so the array has to be reachable across it; it is, in this
       local, which the conservative root scan reads. */
    KList *list = (KList *)kt_gc_allocate(&kt_type_list, sizeof(KList));
    list->elements = elements;
    return (KRef)list;
}

KRef kt_list_viewing(KRef elements) {
    KList *list = (KList *)kt_gc_allocate(&kt_type_array_view_list, sizeof(KList));
    list->elements = elements;
    return (KRef)list;
}

/* The storage of every list with nothing in it. A zero-length array holds nothing to write and no
   list shows its storage, so lists share this one instead of each allocating its own: a growing list
   replaces its storage on the first `add` (`kt_mutable_list_reserve`), never writes into this. It is
   a constant of the image, not an object of the heap, so it is no root and the collector never sees
   it. */
static const KArray kt_empty_elements = {{&kt_type_array}, 0};

static inline KRef kt_shared_empty_elements(void) { return (KRef)&kt_empty_elements; }

KRef kt_list_empty(void) { return kt_list_of(kt_shared_empty_elements()); }

/* `E.entries` over `values`, an array the caller made for it alone and never writes again. */
KRef kt_enum_entries_of(KRef values) {
    KList *list = (KList *)kt_gc_allocate(&kt_type_enum_entries, sizeof(KList));
    list->elements = values;
    return (KRef)list;
}


/* `listOf(x)` — Kotlin's own single-element overload, which is a DIFFERENT declaration from the
   vararg one and not a vararg call of length one: `listOf(anArray)` selects it and answers a list
   holding that array. There is no array yet, so this makes the one the list needs. `value` is a
   root across the allocation the way every other local here is. */
KRef kt_list_single(KRef value) {
    KRef elements = kt_array_new(&kt_type_array, 1);
    kt_elements_of(elements)[0] = value;
    return kt_list_of(elements);
}

/* Both list shapes answer here; see the note on `KMutableList` for why they share the entry point
   rather than each having its own. A growable list's array is capacity, so its SIZE is the field. */
kt_int kt_list_size(KRef list) {
    if (kt_is_mutable_list(list)) {
        return ((const KMutableList *)list)->size;
    }
    if (kt_is_sub_list(list)) {
        const KSubList *view = (const KSubList *)list;
        return kt_sub_list_is_stale(view) ? 0 : view->size;
    }
    if (kt_is_mutable_list(list)) {
        return ((const KMutableList *)list)->size;
    }
    return kt_length_of(((const KList *)list)->elements);
}

kt_boolean kt_list_is_empty(KRef list) { return kt_list_size(list) == 0; }

/* Runtime-owned collection storage, or a program's selected virtual Collection.size getter. */
kt_int kt_collection_size(KRef collection) {
    if (KT_WALK(collection->header.type, collection_size) != NULL) {
        return KT_WALK(collection->header.type, collection_size)(collection);
    }
    if (kt_is_runtime_list(collection)) {
        return kt_list_size(collection);
    }
    kt_int held = kt_map_collection_size(collection);
    if (held < 0) {
        KT_FAIL("krusty: a runtime collection was expected here\n");
    }
    return held;
}

kt_boolean kt_is_runtime_collection(KRef value) {
    return kt_is_runtime_list(value) || kt_is_list_iterator(value) || kt_is_map_iterator(value) ||
           kt_is_unsigned_array(value) || kt_map_collection_size(value) >= 0;
}

kt_int kt_collection_size_or_default(KRef iterable, kt_int fallback) {
    if (!kt_is_instance(iterable, &kt_type_collection_interface)) {
        return fallback;
    }
    return kt_collection_size(iterable);
}

kt_boolean kt_collection_is_empty(KRef collection) { return kt_collection_size(collection) == 0; }

/* ---- Raw `Int` storage of a growable list ----

   A growable list whose elements are all boxed `Int`s keeps them as numbers in an `IntArray`
   instead of as references to boxes. Which storage a list has is the TYPE of its storage array, so
   no field is added and an empty list still starts as the reference array it always had: the first
   boxed `Int` added to an empty list adopts raw storage, and anything else added to a raw list
   (another element kind, `null`, an unchecked cast's wrong value) converts it back to references
   before the write lands. Only a WRITE ever changes the storage: every read leaves it alone and
   boxes the one element it answers, so several threads may read one list at once whatever it
   holds. */

/* A raw list's elements back as references, for the writes that handle references only. The
   allocations can collect; the list is a root in the caller's frame, and the new array is reachable
   through a local from the moment it exists. */
static void kt_list_unraw(KMutableList *list) {
    if (!kt_storage_is_raw(list->elements)) {
        return;
    }
    KRef replacement = kt_array_new(&kt_type_array, kt_length_of(list->elements));
    for (kt_int at = 0; at < list->size; at++) {
        kt_elements_of(replacement)[at] = kt_raw_element(list->elements, at);
    }
    list->elements = replacement;
}

/* An empty list takes raw storage when the first element it is given is a boxed `Int` or `Long`. */
static void kt_list_adopt_raw(KMutableList *list, KRef first) {
    if (list->size == 0 && first != NULL && !kt_storage_is_raw(list->elements)
        && (first->header.type == &kt_type_int || first->header.type == &kt_type_long)
        && !kt_library_quirk(KT_LIBRARY_LISTS_KEEP_BOXED_INTS)) {
        list->elements = kt_array_new(
            first->header.type == &kt_type_int ? &kt_type_int_array : &kt_type_long_array,
            kt_length_of(list->elements));
    }
}

KRef kt_list_get(KRef list, kt_int index) {
    if (kt_is_mutable_list(list)) {
        const KMutableList *growable = (const KMutableList *)list;
        if (index < 0 || index >= growable->size) {
            kt_index_out_of_bounds(index, growable->size);
            return NULL;
        }
        if (kt_storage_is_raw(growable->elements)) {
            return kt_raw_element(growable->elements, index);
        }
        return kt_elements_of(growable->elements)[index];
    }
    if (kt_is_sub_list(list)) {
        const KSubList *view = (const KSubList *)list;
        if (kt_sub_list_is_stale(view)) {
            return NULL;
        }
        if (index < 0 || index >= view->size) {
            kt_index_out_of_bounds(index, view->size);
            return NULL;
        }
        return kt_list_get(view->parent, view->offset + index);
    }
    KRef elements = ((const KList *)list)->elements;
    kt_int size = kt_list_size(list);
    if (index < 0 || index >= size) {
        /* `kt_throw` records the exception and comes back, so the read it forbids is skipped here:
           past the storage it would answer whatever lies there as an element. */
        kt_index_out_of_bounds(index, size);
        return NULL;
    }
    return kt_elements_of(elements)[index];
}

static kt_int kt_sub_list_collection_size(KRef self) { return kt_list_size(self); }

/* `list.subList(from, to)`: the range `[from, to)` of a read-only list as a view of it. The bounds
   are checked as `AbstractList.checkRangeIndexes` does in the common stdlib, with its wording. */
KRef kt_list_sub_list(KRef list, kt_int from, kt_int to) {
    kt_int size = kt_list_size(list);
    if (kt_pending_exception() != NULL) {
        return NULL;
    }
    if (from < 0 || to > size) {
        KRef message = kt_string_utf8("fromIndex: ", 11);
        message = kt_string_plus(message, kt_to_string(kt_box_int(from)));
        message = kt_string_plus(message, kt_string_utf8(", toIndex: ", 11));
        message = kt_string_plus(message, kt_to_string(kt_box_int(to)));
        message = kt_string_plus(message, kt_string_utf8(", size: ", 8));
        message = kt_string_plus(message, kt_to_string(kt_box_int(size)));
        kt_throw(kt_throwable_new(&kt_type_index_out_of_bounds_exception, message));
        return NULL;
    }
    if (from > to) {
        KRef message = kt_string_utf8("fromIndex: ", 11);
        message = kt_string_plus(message, kt_to_string(kt_box_int(from)));
        message = kt_string_plus(message, kt_string_utf8(" > toIndex: ", 12));
        message = kt_string_plus(message, kt_to_string(kt_box_int(to)));
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception, message));
        return NULL;
    }
    KSubList *view = (KSubList *)kt_gc_allocate(
        kt_is_writable_list(list) ? &kt_type_mutable_sub_list : &kt_type_sub_list, sizeof(KSubList));
    view->parent = list;
    view->offset = from;
    view->size = to - from;
    view->modifications = kt_shape_of(list);
    view->writable = kt_is_writable_list(list);
    return (KRef)view;
}

/* `first()` and `last()`. Kotlin raises `NoSuchElementException` on an empty list, with its own
   wording, rather than answering NULL — a list of a nullable element type has a perfectly good
   NULL first element and the two must stay distinguishable. The NULL each answers after raising is
   no element: the caller finds the exception pending and never reads it. */
KRef kt_list_first(KRef list) {
    if (kt_list_size(list) == 0) {
        kt_throw(kt_throwable_new(&kt_type_no_such_element_exception,
                                  kt_string_utf8("List is empty.", 14)));
        return NULL;
    }
    return kt_list_get(list, 0);
}

KRef kt_list_last(KRef list) {
    kt_int size = kt_list_size(list);
    if (size == 0) {
        kt_throw(kt_throwable_new(&kt_type_no_such_element_exception,
                                  kt_string_utf8("List is empty.", 14)));
        return NULL;
    }
    return kt_list_get(list, size - 1);
}

/* Whether an exception is in flight. `kt_throw` records one and comes back, so every walk below
   that asks an iterator for an element or calls back into emitted code -- a lambda, or an element's
   own `equals`, `hashCode` or `toString` -- looks here before it uses the answer: after a raise the
   answer is a placeholder that means nothing, and the walk has to end so the exception reaches its
   caller. Kotlin's own walks are ordinary loops, which a throw leaves at once; one that went on
   would act on the placeholder and call into the program again for the elements after it. */
static kt_boolean kt_raised(void) { return kt_pending_exception() != NULL; }

static kt_boolean kt_more(KRef iterator);

/* Where every walk's `Int` counter starts: zero, as Kotlin's do. A driver moves it near
   `Int.MAX_VALUE` to reach `kt_counter_overflowed` without walking 2^31 elements
   (`walk_count_overflow`), which is what a counter that has come that far looks like; nothing in the
   runtime writes it. */
uint32_t kt_walk_counter_origin;

/* What a walk counts: an element's index, or how many elements matched. */
typedef enum { KT_COUNTS_INDICES, KT_COUNTS_ELEMENTS } KCounter;

/* Kotlin's `checkIndexOverflow` and `checkCountOverflow`, the one check every walk's counter passes
   through: an `Int` index or count that has passed `Int.MAX_VALUE` is an `ArithmeticException`
   with Kotlin's own message, not a wrap. The walks count on the unsigned ring, from
   `kt_walk_counter_origin`, where going past the maximum is defined, and ask this whether they
   have; it raises and answers true when so. */
static kt_boolean kt_counter_overflowed(uint32_t value, KCounter counts) {
    if (value <= 0x7fffffffu) {
        return false;
    }
    if (counts == KT_COUNTS_INDICES) {
        kt_throw_index_overflow();
    } else {
        kt_throw(kt_throwable_new(&kt_type_arithmetic_exception,
                                  kt_string_utf8("Count overflow has happened.", 28)));
    }
    return true;
}

kt_int kt_list_index_of(KRef list, KRef value) {
    kt_int length = kt_list_size(list);
    for (kt_int i = 0; i < length; i++) {
        kt_boolean equal = kt_equals(kt_list_get(list, i), value);
        /* An `equals` that threw answered nothing, whatever it returned: the search ends there with
           no index, so `remove` built on it removes nothing, and no later element is compared. */
        if (kt_raised()) {
            return -1;
        }
        if (equal) {
            return i;
        }
    }
    return -1;
}

kt_int kt_list_last_index_of(KRef list, KRef value) {
    for (kt_int i = kt_list_size(list) - 1; i >= 0; i--) {
        kt_boolean equal = kt_equals(kt_list_get(list, i), value);
        if (kt_raised()) {
            return -1;
        }
        if (equal) {
            return i;
        }
    }
    return -1;
}

kt_boolean kt_list_contains(KRef list, KRef value) { return kt_list_index_of(list, value) >= 0; }

KRef kt_mutable_list_new(void) {
    KMutableList *list = (KMutableList *)kt_gc_allocate(&kt_type_mutable_list, sizeof(KMutableList));
    list->elements = kt_shared_empty_elements();
    list->size = 0;
    list->modifications = 0;
    return (KRef)list;
}

/* The `ArrayList.build()` a `buildList` block ends in. Kotlin/Native keeps the list the block
   filled and marks it read-only: it stays an `ArrayList`, so `is MutableList` holds, and every
   later write raises `UnsupportedOperationException`, as the JVM's `ListBuilder` does. */
KRef kt_mutable_list_build(KRef self) {
    ((KMutableList *)self)->read_only = true;
    return self;
}

/* Kotlin/Native's `checkIsMutable`: a write to a built list raises before it reads anything, its
   index or the element it looks for included. A range of a built list is read-only through its
   root, and raises first the same way. A view of a read-only list refuses its writes itself
   (`kt_sub_list_may_write`). */
static kt_boolean kt_mutable_list_refuses_write(KRef self) {
    KRef root = self;
    while (kt_is_sub_list(root)) {
        if (!((const KSubList *)root)->writable) {
            return false;
        }
        root = ((const KSubList *)root)->parent;
    }
    /* A list the runtime made read-only reaches a write only where a program asked for the JVM's
       `is MutableList` answer; it has no growable layout to read a flag from, and refuses as the
       JVM's read-only lists do. */
    if (!kt_is_list_of(root) && !((const KMutableList *)root)->read_only) {
        return false;
    }
    kt_throw(kt_throwable_new(&kt_type_unsupported_operation_exception, NULL));
    return true;
}

/* `ArrayList(initialCapacity)`. The capacity is a hint and nothing observable depends on a valid
   one, but a NEGATIVE one is an error Kotlin raises, with the JVM's wording, and a program may catch
   it. */
KRef kt_mutable_list_with_capacity(kt_int capacity) {
    if (capacity < 0) {
        KRef message = kt_string_plus(kt_string_utf8("Illegal Capacity: ", 18),
                                      kt_to_string(kt_box_int(capacity)));
        kt_throw(kt_throwable_new(&kt_type_illegal_argument_exception, message));
        return NULL;
    }
    KRef list = kt_mutable_list_new();
    if (capacity > 0) {
        ((KMutableList *)list)->elements = kt_array_new(&kt_type_array, capacity);
    }
    return list;
}

/* Grow to hold at least one more, doubling so that repeated `add` stays linear overall. */
static void kt_mutable_list_reserve(KRef self) {
    KMutableList *list = (KMutableList *)self;
    kt_int capacity = kt_length_of(list->elements);
    if (list->size < capacity) {
        return;
    }
    /* Sized in 64 bits, as `kt_string_builder_reserve` sizes its growth: doubling a capacity past
       half the largest `Int` overflows `kt_int`, which is undefined and in practice comes out
       negative -- a "negative array size" where Kotlin runs out of memory, or a replacement too
       small for the copy that follows. A list already holding as many elements as an `Int` counts
       cannot take another; short of that, a doubling too large for an `Int` asks for the one more
       slot needed, and `kt_array_new` refuses any count whose storage the allocator cannot give.
       Every refusal is out of memory, and it comes before a byte of the old storage is read. */
    kt_long needed = (kt_long)list->size + 1;
    if (needed > 0x7fffffff) {
        kt_fail_oom();
    }
    kt_long grown = capacity == 0 ? 4 : (kt_long)capacity * 2;
    if (grown > 0x7fffffff) {
        grown = needed;
    }
    /* The allocation can collect, and `self` is a root in the caller's frame, so the OLD array
       stays reachable through it until the new one is stored. */
    KRef replacement = kt_array_new(kt_storage_type_of(list->elements), (kt_int)grown);
    kt_array_copy_into(replacement, 0, list->elements);
    list->elements = replacement;
}

/* `mutableListOf(a, b, c)` — a COPY of what the vararg call packed, not a share of it. The array
   belongs to the caller, and this list can be written through. */
KRef kt_mutable_list_of(KRef elements) {
    kt_int length = kt_length_of(elements);
    /* `elements` stays live in this parameter across both allocations. */
    KRef list = kt_mutable_list_with_capacity(length);
    kt_array_copy_into(((KMutableList *)list)->elements, 0, elements);
    ((KMutableList *)list)->size = length;
    return list;
}

/* `listOf(x)` as Kotlin/Native's standard library has it, `arrayListOf(x)`: a growable list of the
   one element, which a program can cast to `MutableList` and add to. Emitted only where the
   program asks for kotlinc-native's runtime; `kt_list_single` is this runtime's own answer. */
KRef kt_mutable_list_single(KRef value) {
    /* `value` stays live in this parameter across the allocations. */
    KRef list = kt_mutable_list_with_capacity(1);
    kt_elements_of(((KMutableList *)list)->elements)[0] = value;
    ((KMutableList *)list)->size = 1;
    return list;
}

/* ---- writing through a view ------------------------------------------------------------------

   Each write lands in the parent at the range's offset, so the parent stays the one place the
   elements live. A structural write then moves the range's size and takes the parent's new shape:
   the range made the change, so it is not stale for it, where a change from anywhere else is. A
   view of a read-only list refuses every write, as the list does. */
static kt_boolean kt_sub_list_may_write(KSubList *view) {
    if (kt_sub_list_is_stale(view)) {
        return false;
    }
    if (!view->writable) {
        kt_throw(kt_throwable_new(&kt_type_unsupported_operation_exception, NULL));
        return false;
    }
    return true;
}

static void kt_sub_list_add_at(KSubList *view, kt_int index, KRef value) {
    if (!kt_sub_list_may_write(view)) {
        return;
    }
    if (index < 0 || index > view->size) {
        kt_index_out_of_bounds(index, view->size);
        return;
    }
    kt_mutable_list_add_at((KRef)view->parent, view->offset + index, value);
    if (kt_pending_exception() != NULL) {
        return;
    }
    view->size++;
    view->version++;
    view->modifications = kt_shape_of(view->parent);
}

static KRef kt_sub_list_remove_at(KSubList *view, kt_int index) {
    if (!kt_sub_list_may_write(view)) {
        return NULL;
    }
    if (index < 0 || index >= view->size) {
        kt_index_out_of_bounds(index, view->size);
        return NULL;
    }
    KRef removed = kt_mutable_list_remove_at(view->parent, view->offset + index);
    if (kt_pending_exception() != NULL) {
        return NULL;
    }
    view->size--;
    view->version++;
    view->modifications = kt_shape_of(view->parent);
    return removed;
}

static KRef kt_sub_list_set(KSubList *view, kt_int index, KRef value) {
    if (!kt_sub_list_may_write(view)) {
        return NULL;
    }
    if (index < 0 || index >= view->size) {
        kt_index_out_of_bounds(index, view->size);
        return NULL;
    }
    return kt_mutable_list_set(view->parent, view->offset + index, value);
}

static void kt_sub_list_clear(KSubList *view) {
    /* An empty range still answers to its list: `AbstractList.clear` is `removeRange(0, size)`, whose
       `size` validates the view before there is anything to remove. */
    if (!kt_sub_list_may_write(view)) {
        return;
    }
    while (view->size > 0) {
        (void)kt_sub_list_remove_at(view, view->size - 1);
        if (kt_pending_exception() != NULL) {
            return;
        }
    }
}

kt_boolean kt_mutable_list_add(KRef self, KRef value) {
    if (kt_mutable_list_refuses_write(self)) {
        return false;
    }
    if (kt_is_sub_list(self)) {
        KSubList *view = (KSubList *)self;
        kt_sub_list_add_at(view, view->size, value);
        return kt_pending_exception() == NULL;
    }
    KMutableList *list = (KMutableList *)self;
    kt_list_adopt_raw(list, value);
    if (kt_storage_is_raw(list->elements)) {
        if (kt_raw_accepts(list->elements, value)) {
            kt_mutable_list_reserve(self);
            kt_raw_store(list->elements, list->size++, value);
            list->modifications++;
            return true;
        }
        kt_list_unraw(list);
    }
    kt_mutable_list_reserve(self);
    kt_elements_of(list->elements)[list->size++] = value;
    list->modifications++;
    /* Kotlin's `MutableList.add` answers whether the list changed, which for a list is always. */
    return true;
}

/* `add` at a site whose element type is `Int`: the number goes straight into raw storage, with no
   box made for it. A list that is not raw takes the boxed path, which also decides when an empty
   list becomes raw, so the two entries leave a list in the same state. */
kt_boolean kt_mutable_list_add_int(KRef self, kt_int value) {
    if (kt_is_mutable_list(self)) {
        KMutableList *list = (KMutableList *)self;
        if (!list->read_only && kt_storage_is_raw_int(list->elements)) {
            kt_mutable_list_reserve(self);
            kt_ints_of(list->elements)[list->size++] = value;
            list->modifications++;
            return true;
        }
    }
    return kt_mutable_list_add(self, kt_box_int(value));
}

/* `add` at a site whose element type is `Long`: see `kt_mutable_list_add_int`. */
kt_boolean kt_mutable_list_add_long(KRef self, kt_long value) {
    if (kt_is_mutable_list(self)) {
        KMutableList *list = (KMutableList *)self;
        if (!list->read_only && kt_storage_is_raw_long(list->elements)) {
            kt_mutable_list_reserve(self);
            kt_longs_of(list->elements)[list->size++] = value;
            list->modifications++;
            return true;
        }
    }
    return kt_mutable_list_add(self, kt_box_long(value));
}

/* `ArrayList.ensureCapacity(minCapacity)`: storage for at least that many elements. Growing the
   storage counts as a modification, as it does in the standard library, so an iterator taken
   before it fails afterwards; a request the storage already satisfies changes nothing. A range of
   a list owns no storage of its own, and a negative request is one the storage satisfies, so it
   changes nothing. Like the standard library's, the entry does not check mutability. */
void kt_mutable_list_ensure_capacity(KRef self, kt_int minimum) {
    if (kt_is_sub_list(self)) {
        return;
    }
    KMutableList *list = (KMutableList *)self;
    if (minimum <= kt_length_of(list->elements)) {
        return;
    }
    /* The allocation can collect, and `self` is a root in the caller's frame, so the old array
       stays reachable through it until the new one is stored. */
    KRef replacement = kt_array_new(kt_storage_type_of(list->elements), minimum);
    kt_array_copy_into(replacement, 0, list->elements);
    list->elements = replacement;
    list->modifications++;
}

/* `ArrayList.trimToSize()`: storage for exactly the elements held. As in the standard library it
   is always a modification, even when the storage already fits, so an iterator taken before it
   fails afterwards. */
void kt_mutable_list_trim_to_size(KRef self) {
    KMutableList *list = (KMutableList *)self;
    if (list->size < kt_length_of(list->elements)) {
        /* The allocation can collect, and `self` is a root in the caller's frame, so the old array
           stays reachable through it until the new one is stored. */
        KRef replacement = kt_array_new(kt_storage_type_of(list->elements), list->size);
        kt_array_copy_range(list->elements, 0, replacement, 0, list->size);
        list->elements = replacement;
    }
    list->modifications++;
}

/* `list += elements` and `addAll(elements)`, where the right-hand side is something to walk. Kotlin
   has one `plusAssign` per shape of that — an `Iterable`, an `Array`, a `Sequence` — and each
   appends every element in order.

   A LIST argument is read up to the size it had when the call began. When it is read is the
   difference between kotlinc-native and the JVM. Kotlin/Native's `ArrayList.addAll` makes room for
   the new elements first, then walks the argument: a range of this very list is then invalidated
   before it is read, so the call raises `ConcurrentModificationException` and leaves the list grown
   by that many nulls (`Quirk::ArrayListAddAllGrowsBeforeReadingItsArgument`). The JVM's takes
   `c.toArray()` first, so the same call appends the range; `read_first` asks for that, under
   `-Xfix-kotlinc-defects`. Either way `xs.addAll(xs)` doubles the list: its walk starts after the
   room is made, and reads only the elements that were there. */
/* Kotlin/Native's `addAllInternal`: room for `count` elements first, then that many read from the
   argument's iterator, which is never asked `hasNext`. */
static void kt_list_append_counted(KRef self, KRef elements, kt_int count) {
    KMutableList *list = (KMutableList *)self;
    kt_list_unraw(list);
    kt_int at = list->size;
    for (kt_int added = 0; added < count; added++) {
        kt_mutable_list_reserve(self);
        kt_elements_of(list->elements)[list->size++] = NULL;
    }
    list->modifications++;
    KRef iterator = kt_iterable_iterator(elements);
    if (kt_raised()) {
        return;
    }
    for (kt_int read = 0; read < count; read++) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return;
        }
        kt_elements_of(list->elements)[at + read] = element;
    }
}

static void kt_list_append_all(KRef self, KRef elements, kt_boolean read_first) {
    if (kt_mutable_list_refuses_write(self)) {
        return;
    }
    if (elements != NULL
        && (kt_is_runtime_list(elements))) {
        kt_int count = kt_list_size(elements);
        if (kt_raised()) {
            return;
        }
        if (!read_first && !kt_is_sub_list(self)) {
            kt_list_append_counted(self, elements, count);
            return;
        }
        /* The array is a root across the allocations the appends make. */
        KRef snapshot = kt_array_new(&kt_type_array, count);
        for (kt_int at = 0; at < count; at++) {
            KRef element = kt_list_get(elements, at);
            if (kt_raised()) {
                return;
            }
            kt_elements_of(snapshot)[at] = element;
        }
        for (kt_int at = 0; at < count; at++) {
            kt_mutable_list_add(self, kt_elements_of(snapshot)[at]);
            if (kt_raised()) {
                return;
            }
        }
        return;
    }
    /* A collection of the program's own. This runtime walks it until its iterator ends and never
       asks its size. A program that asks for kotlinc-native's runtime gets that library's calls:
       `size`, then `iterator()`, then that many `next()`
       (`Quirk::ArrayListAddAllAsksItsArgumentsSize`). */
    if (kt_library_quirk(KT_LIBRARY_ADD_ALL_ASKS_ITS_ARGUMENTS_SIZE) && elements != NULL &&
        !kt_is_sub_list(self) && !kt_is_runtime_collection(elements) &&
        kt_is_instance(elements, &kt_type_collection_interface)) {
        kt_int count = kt_collection_size(elements);
        if (kt_raised()) {
            return;
        }
        kt_list_append_counted(self, elements, count);
        return;
    }
    KRef iterator = kt_iterable_iterator(elements);
    if (kt_raised()) {
        return;
    }
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return;
        }
        kt_mutable_list_add(self, element);
    }
}

void kt_mutable_list_add_all(KRef self, KRef elements) {
    kt_list_append_all(self, elements, false);
}

/* Make room for `count` elements at `index` of a list that is no range: the storage grows to hold
   them, the elements from `index` on move up by `count` in one pass, and the gap keeps the values it
   held before the shift, as in kotlinc-native, until the caller fills it. The index is already checked. Answers whether it succeeded: a failed growth
   raises and leaves the list as it was. */
static kt_boolean kt_mutable_list_open_gap(KRef self, kt_int index, kt_int count) {
    KMutableList *list = (KMutableList *)self;
    kt_list_unraw(list);
    kt_int before = list->size;
    for (kt_int added = 0; added < count; added++) {
        kt_mutable_list_reserve(self);
        if (kt_raised()) {
            list->size = before;
            return false;
        }
        kt_elements_of(list->elements)[list->size++] = NULL;
    }
    KRef *elements = kt_elements_of(list->elements);
    for (kt_int at = before; at > index; at--) {
        elements[at - 1 + count] = elements[at - 1];
    }
    list->modifications++;
    return true;
}

/* `addAll(index, elements)`: insert every element of a collection at `index`, in its iteration
   order, answering whether the argument held any. The index is checked against the size before
   anything moves, as Kotlin/Native's `ArrayList.addAll(index, elements)` does.

   The argument's size is read once, up front. As `kt_list_append_all` explains for `addAll(elements)`,
   kotlinc-native then opens the gap and only afterwards walks the argument, so an argument that is
   this very list is walked as it stands after the shift; `read_first` takes the elements before
   anything moves, as the JVM does, under `-Xfix-kotlinc-defects`. A range of a list has no storage
   of its own, so it inserts the elements of a snapshot one by one through its parent. */
static kt_boolean kt_list_insert_all(KRef self, kt_int index, KRef elements, kt_boolean read_first) {
    if (kt_mutable_list_refuses_write(self)) {
        return false;
    }
    kt_int size = kt_list_size(self);
    if (kt_raised()) {
        return false;
    }
    if (index < 0 || index > size) {
        kt_index_out_of_bounds(index, size);
        return false;
    }
    kt_int count = kt_collection_size(elements);
    if (kt_raised()) {
        return false;
    }
    kt_boolean range = kt_is_sub_list(self);
    if (!read_first && !range) {
        if (!kt_mutable_list_open_gap(self, index, count)) {
            return false;
        }
        KRef iterator = kt_iterable_iterator(elements);
        if (kt_raised()) {
            return false;
        }
        KMutableList *list = (KMutableList *)self;
        for (kt_int read = 0; read < count; read++) {
            KRef element = kt_iterator_next(iterator);
            if (kt_raised()) {
                return false;
            }
            kt_elements_of(list->elements)[index + read] = element;
        }
        return count > 0;
    }
    /* The array is a root across the allocations the inserts make. */
    KRef snapshot = kt_array_new(&kt_type_array, count);
    KRef iterator = kt_iterable_iterator(elements);
    if (kt_raised()) {
        return false;
    }
    for (kt_int at = 0; at < count; at++) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return false;
        }
        kt_elements_of(snapshot)[at] = element;
    }
    if (!range) {
        if (!kt_mutable_list_open_gap(self, index, count)) {
            return false;
        }
        KMutableList *list = (KMutableList *)self;
        for (kt_int at = 0; at < count; at++) {
            kt_elements_of(list->elements)[index + at] = kt_elements_of(snapshot)[at];
        }
        return count > 0;
    }
    for (kt_int at = 0; at < count; at++) {
        kt_mutable_list_add_at(self, index + at, kt_elements_of(snapshot)[at]);
        if (kt_raised()) {
            return false;
        }
    }
    return count > 0;
}

kt_boolean kt_mutable_list_add_all_at(KRef self, kt_int index, KRef elements) {
    return kt_list_insert_all(self, index, elements, false);
}

kt_boolean kt_mutable_list_add_all_at_reading_first(KRef self, kt_int index, KRef elements) {
    return kt_list_insert_all(self, index, elements, true);
}

/* `ArrayList(elements)`: a new list holding the elements of any collection, in its iteration order,
   read once now. The list owns its own storage, so a later write to either is not seen by the
   other. */
KRef kt_mutable_list_copy_of(KRef elements) {
    KRef list = kt_mutable_list_new();
    /* A new list is no range's parent, so either reading gives the same list. */
    kt_mutable_list_add_all(list, elements);
    return kt_raised() ? NULL : list;
}

KRef kt_mutable_list_set(KRef self, kt_int index, KRef value) {
    if (kt_mutable_list_refuses_write(self)) {
        return NULL;
    }
    if (kt_is_sub_list(self)) {
        return kt_sub_list_set((KSubList *)self, index, value);
    }
    KMutableList *list = (KMutableList *)self;
    /* Returns straight after raising, as `add(index, e)` and `removeAt` below do: `kt_throw` records
       the exception and comes back, and the write it forbids would land outside the elements --
       over the storage's length for -1, past its end for an index beyond the capacity. Kotlin
       leaves the list untouched. */
    if (index < 0 || index >= list->size) {
        kt_index_out_of_bounds(index, list->size);
        return NULL;
    }
    if (kt_storage_is_raw(list->elements)) {
        if (kt_raw_accepts(list->elements, value)) {
            KRef previous = kt_raw_element(list->elements, index);
            kt_raw_store(list->elements, index, value);
            return previous;
        }
        kt_list_unraw(list);
    }
    KRef *slot = &kt_elements_of(list->elements)[index];
    KRef previous = *slot;
    *slot = value;
    return previous;
}

void kt_mutable_list_add_at(KRef self, kt_int index, KRef value) {
    if (kt_mutable_list_refuses_write(self)) {
        return;
    }
    if (kt_is_sub_list(self)) {
        kt_sub_list_add_at((KSubList *)self, index, value);
        return;
    }
    KMutableList *list = (KMutableList *)self;
    if (index < 0 || index > list->size) {
        kt_index_out_of_bounds(index, list->size);
        return;
    }
    kt_list_adopt_raw(list, value);
    if (kt_storage_is_raw(list->elements)) {
        if (kt_raw_accepts(list->elements, value)) {
            kt_mutable_list_reserve(self);
            kt_raw_move(list->elements, index + 1, index, list->size - index);
            kt_raw_store(list->elements, index, value);
            list->size++;
            list->modifications++;
            return;
        }
        kt_list_unraw(list);
    }
    kt_mutable_list_reserve(self);
    KRef *elements = kt_elements_of(list->elements);
    for (kt_int at = list->size; at > index; at--) {
        elements[at] = elements[at - 1];
    }
    elements[index] = value;
    list->size++;
    list->modifications++;
}

KRef kt_mutable_list_remove_at(KRef self, kt_int index) {
    if (kt_mutable_list_refuses_write(self)) {
        return NULL;
    }
    if (kt_is_sub_list(self)) {
        return kt_sub_list_remove_at((KSubList *)self, index);
    }
    KMutableList *list = (KMutableList *)self;
    if (index < 0 || index >= list->size) {
        kt_index_out_of_bounds(index, list->size);
        return NULL;
    }
    if (kt_storage_is_raw(list->elements)) {
        KRef removed_number = kt_raw_element(list->elements, index);
        kt_raw_move(list->elements, index, index + 1, list->size - index - 1);
        list->size--;
        list->modifications++;
        return removed_number;
    }
    KRef *elements = kt_elements_of(list->elements);
    KRef removed = elements[index];
    for (kt_int at = index; at + 1 < list->size; at++) {
        elements[at] = elements[at + 1];
    }
    /* Clear the vacated slot so the collector stops tracing what the list no longer holds. */
    elements[--list->size] = NULL;
    list->modifications++;
    return removed;
}

kt_boolean kt_mutable_list_remove(KRef self, KRef value) {
    if (kt_mutable_list_refuses_write(self)) {
        return false;
    }
    kt_int at = kt_list_index_of(self, value);
    if (at < 0) {
        return false;
    }
    kt_mutable_list_remove_at(self, at);
    return true;
}

/* `removeAll` / `retainAll`: walk the receiver and drop each element `elements` does or does not
   contain, answering whether the receiver changed. Kotlin asks `contains` of the live argument,
   including when the argument is the receiver itself, so this does not snapshot it. */
static kt_boolean kt_mutable_list_drop_where(KRef self, KRef elements, kt_boolean drop_contained) {
    if (kt_mutable_list_refuses_write(self)) {
        return false;
    }
    kt_boolean changed = false;
    kt_int at = 0;
    while (at < kt_list_size(self)) {
        KRef element = kt_list_get(self, at);
        if (kt_raised()) {
            return false;
        }
        kt_boolean contained = kt_iterable_contains(elements, element);
        if (kt_raised()) {
            return false;
        }
        if (contained == drop_contained) {
            kt_mutable_list_remove_at(self, at);
            if (kt_raised()) {
                return false;
            }
            changed = true;
        } else {
            at++;
        }
    }
    return changed;
}

kt_boolean kt_mutable_list_remove_all(KRef self, KRef elements) {
    return kt_mutable_list_drop_where(self, elements, true);
}

kt_boolean kt_mutable_list_retain_all(KRef self, KRef elements) {
    return kt_mutable_list_drop_where(self, elements, false);
}

void kt_mutable_list_clear(KRef self) {
    if (kt_mutable_list_refuses_write(self)) {
        return;
    }
    if (kt_is_sub_list(self)) {
        kt_sub_list_clear((KSubList *)self);
        return;
    }
    KMutableList *list = (KMutableList *)self;
    if (kt_storage_is_raw(list->elements)) {
        list->size = 0;
        list->modifications++;
        return;
    }
    KRef *elements = kt_elements_of(list->elements);
    for (kt_int at = 0; at < list->size; at++) {
        elements[at] = NULL;
    }
    list->size = 0;
    list->modifications++;
}

/* ---- `Collection` / `MutableCollection` members over whichever runtime collection is behind ----

   A receiver typed by `Collection` itself may hold either list shape, a set, or one of a map's
   views; the descriptor says which, and each member below hands over to that shape's own. A list
   the runtime made read-only answers a mutation the way Kotlin's does. */

static kt_boolean kt_read_only_list(KRef value) {
    if (!kt_is_list_of(value) && !(kt_is_sub_list(value) && !kt_is_writable_list(value))) {
        return false;
    }
    kt_throw(kt_throwable_new(&kt_type_unsupported_operation_exception, NULL));
    return true;
}

/* `containsAll`: every element of `elements` is one `contains` answers for. */
kt_boolean kt_collection_contains_all(KRef self, KRef elements) {
    KRef iterator = kt_iterable_iterator(elements);
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return false;
        }
        kt_boolean held = kt_iterable_contains(self, element);
        if (kt_raised() || !held) {
            return false;
        }
    }
    return !kt_raised();
}

kt_boolean kt_mutable_collection_add(KRef self, KRef value) {
    if (kt_read_only_list(self)) {
        return false;
    }
    return kt_is_writable_list(self) ? kt_mutable_list_add(self, value) : kt_set_add(self, value);
}

/* `add` to a collection at a site whose element is an `Int` not yet boxed: a list able to keep
   the number takes it as it is, and any other collection takes the box it would have been
   handed. */
kt_boolean kt_mutable_collection_add_int(KRef self, kt_int value) {
    if (kt_read_only_list(self)) {
        return false;
    }
    return kt_is_writable_list(self) ? kt_mutable_list_add_int(self, value)
                                    : kt_set_add(self, kt_box_int(value));
}

kt_boolean kt_mutable_collection_remove(KRef self, KRef value) {
    if (kt_read_only_list(self)) {
        return false;
    }
    return kt_is_writable_list(self) ? kt_mutable_list_remove(self, value)
                                    : kt_set_remove(self, value);
}

kt_boolean kt_mutable_collection_remove_all(KRef self, KRef elements) {
    if (kt_read_only_list(self)) {
        return false;
    }
    return kt_is_writable_list(self) ? kt_mutable_list_remove_all(self, elements)
                                    : kt_set_remove_all(self, elements);
}

kt_boolean kt_mutable_collection_retain_all(KRef self, KRef elements) {
    if (kt_read_only_list(self)) {
        return false;
    }
    return kt_is_writable_list(self) ? kt_mutable_list_retain_all(self, elements)
                                    : kt_set_retain_all(self, elements);
}

void kt_mutable_collection_clear(KRef self) {
    if (kt_read_only_list(self)) {
        return;
    }
    if (kt_is_writable_list(self)) {
        kt_mutable_list_clear(self);
    } else {
        kt_map_clear(self);
    }
}

/* `addAll`: whether the receiver changed. A list appends every element (Kotlin's answer is that the
   argument was not empty), read as `kt_list_append_all` says; a set adds each it lacks. */
static kt_boolean kt_collection_add_all(KRef self, KRef elements, kt_boolean read_first) {
    if (kt_read_only_list(self)) {
        return false;
    }
    if (kt_is_writable_list(self)) {
        kt_int before = kt_list_size(self);
        kt_list_append_all(self, elements, read_first);
        return !kt_raised() && kt_list_size(self) != before;
    }
    if (!kt_set_check_mutable(self)) {
        return false;
    }
    kt_boolean changed = false;
    KRef iterator = kt_iterable_iterator(elements);
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return false;
        }
        changed = kt_set_add(self, element) || changed;
        if (kt_raised()) {
            return false;
        }
    }
    return changed;
}

kt_boolean kt_mutable_collection_add_all(KRef self, KRef elements) {
    return kt_collection_add_all(self, elements, false);
}

kt_boolean kt_mutable_collection_add_all_reading_first(KRef self, KRef elements) {
    return kt_collection_add_all(self, elements, true);
}

static const KType *kt_list_iterator_type_of(KRef list) {
    if (kt_is_mutable_list(list)) {
        return &kt_list_iterator_types[KT_ARRAY_LIST_ITERATOR];
    }
    if (list->header.type == &kt_type_enum_entries) {
        return &kt_list_iterator_types[KT_ABSTRACT_LIST_ITERATOR];
    }
    return &kt_list_iterator_types[KT_LIST_ITERATOR];
}

static void kt_list_iterator_fill(KListIterator *iterator, KRef list) {
    iterator->list = list;
    iterator->at = 0;
    iterator->last = -1;
    iterator->modifications = kt_list_version(list);
}

KRef kt_list_iterator(KRef list) {
    KListIterator *iterator =
        (KListIterator *)kt_gc_allocate(kt_list_iterator_type_of(list), sizeof(KListIterator));
    kt_list_iterator_fill(iterator, list);
    return (KRef)iterator;
}

/* `listIterator(index)`: the iterator of `kt_list_iterator`, whose next element is the one at
   `index`. An index outside `0..size` raises, as Kotlin/Native's `ArrayList.listIterator` does. */
KRef kt_list_list_iterator(KRef list, kt_int index) {
    kt_int size = kt_list_size(list);
    if (kt_pending_exception() != NULL) {
        return NULL;
    }
    if (index < 0 || index > size) {
        kt_index_out_of_bounds(index, size);
        return NULL;
    }
    KRef iterator = kt_list_iterator(list);
    /* A read-only list's and an enum's entries' iterators implement `Iterator` alone; this one
       is a `ListIterator` too. The growable list's already is. */
    if (iterator->header.type == &kt_list_iterator_types[KT_LIST_ITERATOR] ||
        iterator->header.type == &kt_list_iterator_types[KT_ABSTRACT_LIST_ITERATOR]) {
        iterator->header.type = &kt_list_iterator_types[KT_READ_ONLY_LIST_ITERATOR];
    }
    ((KListIterator *)iterator)->at = index;
    return iterator;
}

KRef kt_list_list_iterator_from_start(KRef list) {
    return kt_list_list_iterator(list, 0);
}

/* `cursor < size`, as Kotlin/Native's `ArrayList` iterator answers it (`Itr.hasNext` in the
   stdlib's `ArrayList.kt`): a walk whose last element removes an element leaves the cursor past the
   end, and the walk ends there without a `ConcurrentModificationException`. The JVM's `ArrayList`
   answers `cursor != size` and goes on to a `next()` that raises; the runtime behaves as
   Kotlin/Native does, and `map_mutated_source` declares the difference. */
kt_boolean kt_list_iterator_has_next(KRef iterator) {
    const KListIterator *self = (const KListIterator *)iterator;
    /* A list that holds its own storage answers its size from it: a loop asks this once per
       element, and `kt_list_size` tells the shapes apart each time. */
    const KType *shape = self->list->header.type;
    if (shape == &kt_type_mutable_list) {
        return self->at < ((const KMutableList *)self->list)->size;
    }
    if (shape == &kt_type_list) {
        return self->at < kt_length_of(((const KList *)self->list)->elements);
    }
    return self->at < kt_list_size(self->list);
}

/* The step of `next()` on a list's iterator: the index of the element it answers, with the cursor
   moved past it, or -1 once an exception is recorded. */
static kt_int kt_list_iterator_step(KListIterator *self) {
    /* The step of a list that holds its own storage, when nothing is wrong: the list is as it was
       when the walk began and the cursor is inside it. Everything else, including every error, is
       the general path below. */
    const KType *shape = self->list->header.type;
    if (shape == &kt_type_mutable_list) {
        const KMutableList *list = (const KMutableList *)self->list;
        if (list->modifications == self->modifications && self->at >= 0 && self->at < list->size) {
            self->last = self->at;
            return self->at++;
        }
    } else if (shape == &kt_type_list) {
        const KList *list = (const KList *)self->list;
        if (self->modifications == 0 && self->at >= 0 &&
            self->at < kt_length_of(list->elements)) {
            self->last = self->at;
            return self->at++;
        }
    }
    /* Checked BEFORE the bound, because that is the order the difference shows in: a `remove`
       during the walk can leave the cursor inside the shortened list, where the bound says nothing
       is wrong and Kotlin still raises. */
    if (kt_list_version(self->list) != self->modifications) {
        kt_throw(kt_throwable_new(&kt_type_concurrent_modification_exception, NULL));
        return -1;
    }
    kt_int size = kt_list_size(self->list);
    /* A range whose list changed raised `ConcurrentModificationException` and answered no size;
       that exception is the one the walk ends with, not an exhausted list's. */
    if (kt_pending_exception() != NULL) {
        return -1;
    }
    if (self->at >= size) {
        kt_throw(kt_throwable_new(&kt_type_no_such_element_exception, NULL));
        return -1;
    }
    self->last = self->at;
    return self->at++;
}

KRef kt_list_iterator_next(KRef iterator) {
    KListIterator *self = (KListIterator *)iterator;
    kt_int at = kt_list_iterator_step(self);
    if (at < 0) {
        return NULL;
    }
    /* The step proved the index, so a list that holds references hands the element over as is. */
    const KType *shape = self->list->header.type;
    if (shape == &kt_type_list) {
        return kt_elements_of(((const KList *)self->list)->elements)[at];
    }
    if (shape == &kt_type_mutable_list) {
        const KMutableList *list = (const KMutableList *)self->list;
        if (!kt_storage_is_raw(list->elements)) {
            return kt_elements_of(list->elements)[at];
        }
    }
    return kt_list_get(self->list, at);
}

/* `listIterator(index)`: an iterator whose first `next()` answers the element at `index`, and
   whose first `previous()` the one before it. `index` may be the size, where `next()` has nothing
   left; past that, or below zero, it is an `IndexOutOfBoundsException`, as Kotlin's
   `checkPositionIndex` raises. */
KRef kt_list_iterator_at(KRef list, kt_int index) {
    kt_int size = kt_list_size(list);
    if (index < 0 || index > size) {
        kt_index_out_of_bounds(index, size);
        return NULL;
    }
    KRef iterator = kt_list_iterator(list);
    ((KListIterator *)iterator)->at = index;
    return iterator;
}

static KListIterator *kt_list_iterator_of(KRef iterator) {
    if (!kt_is_list_iterator(iterator)) {
        KT_FAIL("krusty: a list iterator was expected here\n");
    }
    return (KListIterator *)iterator;
}

kt_boolean kt_list_iterator_has_previous(KRef iterator) {
    return kt_list_iterator_of(iterator)->at > 0;
}

/* The element before the cursor, which moves back over it. Checked against modification first,
   as `next()` is, then against the start: there is no element before the first. */
KRef kt_list_iterator_previous(KRef iterator) {
    KListIterator *self = kt_list_iterator_of(iterator);
    if (kt_is_mutable_list(self->list) &&
        ((const KMutableList *)self->list)->modifications != self->modifications) {
        kt_throw(kt_throwable_new(&kt_type_concurrent_modification_exception, NULL));
        return NULL;
    }
    if (self->at <= 0) {
        kt_throw(kt_throwable_new(&kt_type_no_such_element_exception, NULL));
        return NULL;
    }
    self->last = --self->at;
    return kt_list_get(self->list, self->at);
}

/* `MutableListIterator.set`: replaces the element the last `next()` or `previous()` answered. As
   Kotlin/Native's does, it raises `ConcurrentModificationException` when the list changed under
   the iterator and `IllegalStateException` when there is no such element yet. */
void kt_list_iterator_set(KRef iterator, KRef element) {
    KListIterator *self = kt_list_iterator_of(iterator);
    if (kt_list_version(self->list) != self->modifications) {
        kt_throw(kt_throwable_new(&kt_type_concurrent_modification_exception, NULL));
        return;
    }
    if (self->last < 0) {
        kt_illegal_state(kt_string_utf8("Call next() or previous() before replacing an element.", 54));
        return;
    }
    (void)kt_mutable_list_set(self->list, self->last, element);
}

static void kt_list_iterator_remove(KRef iterator);

/* `MutableIterator.remove` of one of the runtime's iterators: a map's, set's or view's, or a
   list's. */
void kt_iterator_remove(KRef iterator) {
    if (kt_is_map_iterator(iterator)) {
        kt_map_iterator_remove(iterator);
        return;
    }
    kt_list_iterator_remove(iterator);
}

/* A list iterator's `remove`: removes the element the last `next()` or `previous()` answered and
   leaves the iterator just before what followed it. As Kotlin/Native's does, it raises
   `ConcurrentModificationException` when the list changed under the iterator and
   `IllegalStateException` when there is no such element yet or it was already removed. */
static void kt_list_iterator_remove(KRef iterator) {
    KListIterator *self = kt_list_iterator_of(iterator);
    if (kt_list_version(self->list) != self->modifications) {
        kt_throw(kt_throwable_new(&kt_type_concurrent_modification_exception, NULL));
        return;
    }
    if (self->last < 0) {
        kt_illegal_state(kt_string_utf8("Call next() or previous() before removing element from the iterator.", 66));
        return;
    }
    (void)kt_mutable_list_remove_at(self->list, self->last);
    if (kt_pending_exception() != NULL) {
        return;
    }
    self->at = self->last;
    self->last = -1;
    self->modifications = kt_list_version(self->list);
}

/* `MutableListIterator.add`: inserts the element before the one `next()` would answer, after the
   one `previous()` would; the next `next()` is unaffected and the next `previous()` answers it. */
void kt_list_iterator_add(KRef iterator, KRef element) {
    KListIterator *self = kt_list_iterator_of(iterator);
    if (kt_list_version(self->list) != self->modifications) {
        kt_throw(kt_throwable_new(&kt_type_concurrent_modification_exception, NULL));
        return;
    }
    kt_mutable_list_add_at(self->list, self->at, element);
    if (kt_pending_exception() != NULL) {
        return;
    }
    self->at++;
    self->last = -1;
    self->modifications = kt_list_version(self->list);
}

kt_int kt_list_iterator_next_index(KRef iterator) { return kt_list_iterator_of(iterator)->at; }

kt_int kt_list_iterator_previous_index(KRef iterator) {
    return kt_list_iterator_of(iterator)->at - 1;
}

/* An `Iterable` or an `Iterator` that the generator could only type by the INTERFACE — a generic
   body, an inlined stdlib extension — may be holding either of the two things this runtime can
   iterate. The static type cannot say which, so the descriptor does.

   `next` answers a reference for the same reason the question arises: a receiver typed by the
   interface has its element type erased, so what a caller there expects is the boxed element. */
/* ---- iterating an array or a string ---------------------------------------------------------- */

/* Neither an array nor a `String` is a `kotlin.collections.Iterable`, and Kotlin still lets a
   program reach every `Iterable` member on one — through an extension, or through a `for` loop the
   frontend turns into a counted walk before this runtime sees it. What arrives here is the other
   case: the receiver kept as a value and asked for an iterator. One iterator each, because the
   element of an array is read at its own width and boxed by its own descriptor, and the "element"
   of a string is a UTF-16 unit the text does not store as one. */
typedef struct KWalk {
    KObjectHeader header;
    KRef over;
    kt_int at;
    /* For a `String` only, where the chars iterator keeps its PLACE in the text: the byte offset of
       the next unit, and the trailing surrogate owed when the last unit handed out was the leading
       half of a pair (zero when none is, as in `KUnits`). Finding unit `at` from the first byte on
       every step made walking a string quadratic in its length. A string's text never changes, so
       the place stays valid; a builder's can, and a builder is walked by index instead. */
    kt_int byte_at;
    kt_char trailing;
} KWalk;

static const uint32_t kt_walk_offsets[] = {offsetof(KWalk, over)};

/* The abstract iterators of the primitive element kinds a range does not have, which an array's
   iterator subclasses as it subclasses `IntIterator`; like those, each implements `Iterator`. */
#define KT_ABSTRACT_ITERATOR(identifier, simple)                                                   \
    const KType identifier = {KT_NAMED("kotlin.collections.", simple),                             \
                              .instance_size = sizeof(KObjectHeader),                              \
                              .super = &kt_type_any,                                               \
                              .vtable = kt_any_vtable,                                             \
                              .vtable_length = 3,                                                  \
                              .interfaces = kt_iterator_interfaces,                                \
                              .interface_count = 1};
KT_ABSTRACT_ITERATOR(kt_type_boolean_iterator, "BooleanIterator")
KT_ABSTRACT_ITERATOR(kt_type_byte_iterator, "ByteIterator")
KT_ABSTRACT_ITERATOR(kt_type_short_iterator, "ShortIterator")
KT_ABSTRACT_ITERATOR(kt_type_float_iterator, "FloatIterator")
KT_ABSTRACT_ITERATOR(kt_type_double_iterator, "DoubleIterator")
#undef KT_ABSTRACT_ITERATOR

/* An array's iterator, one class per array kind as Kotlin/Native has: `kotlin.ArrayIterator` for an
   `Array<T>`, `kotlin.IntArrayIterator` (a subclass of `IntIterator`) and kin for the primitive
   arrays, and `kotlin.UIntArray.Iterator` and kin for the unsigned ones, which subclass `Any` and
   implement `Iterator`. The JVM names the signed ones `kotlin.jvm.internal.ArrayIntIterator` and
   so on, from the same superclasses; this runtime is the native one. They share `KWalk` and are
   told apart from every other iterator by being entries of this one table, in `kt_array_kinds`'s
   order. */
#define KT_ARRAY_ITERATOR(package, simple, parent, marker, markers)                                \
    {KT_NAMED(package, simple),                                                                    \
     .instance_size = sizeof(KWalk),                                                               \
     .reference_count = 1,                                                                         \
     .reference_offsets = kt_walk_offsets,                                                         \
     .super = parent,                                                                              \
     .vtable = kt_any_vtable,                                                                      \
     .vtable_length = 3,                                                                           \
     .interfaces = marker,                                                                         \
     .interface_count = markers}
static const KType kt_array_iterators[] = {
    KT_ARRAY_ITERATOR("kotlin.", "ArrayIterator", &kt_type_any, kt_iterator_interfaces, 1),
    KT_ARRAY_ITERATOR("kotlin.", "BooleanArrayIterator", &kt_type_boolean_iterator, NULL, 0),
    KT_ARRAY_ITERATOR("kotlin.", "ByteArrayIterator", &kt_type_byte_iterator, NULL, 0),
    KT_ARRAY_ITERATOR("kotlin.", "CharArrayIterator", &kt_type_char_iterator, NULL, 0),
    KT_ARRAY_ITERATOR("kotlin.", "ShortArrayIterator", &kt_type_short_iterator, NULL, 0),
    KT_ARRAY_ITERATOR("kotlin.", "IntArrayIterator", &kt_type_int_iterator, NULL, 0),
    KT_ARRAY_ITERATOR("kotlin.", "LongArrayIterator", &kt_type_long_iterator, NULL, 0),
    KT_ARRAY_ITERATOR("kotlin.", "FloatArrayIterator", &kt_type_float_iterator, NULL, 0),
    KT_ARRAY_ITERATOR("kotlin.", "DoubleArrayIterator", &kt_type_double_iterator, NULL, 0),
    KT_ARRAY_ITERATOR("kotlin.UByteArray.", "Iterator", &kt_type_any, kt_iterator_interfaces, 1),
    KT_ARRAY_ITERATOR("kotlin.UShortArray.", "Iterator", &kt_type_any, kt_iterator_interfaces, 1),
    KT_ARRAY_ITERATOR("kotlin.UIntArray.", "Iterator", &kt_type_any, kt_iterator_interfaces, 1),
    KT_ARRAY_ITERATOR("kotlin.ULongArray.", "Iterator", &kt_type_any, kt_iterator_interfaces, 1),
};
#undef KT_ARRAY_ITERATOR

/* The array kinds, in `kt_array_iterators`'s order. */
static const KType *const kt_array_kinds[] = {
    &kt_type_array,       &kt_type_boolean_array, &kt_type_byte_array,  &kt_type_char_array,
    &kt_type_short_array, &kt_type_int_array,     &kt_type_long_array,  &kt_type_float_array,
    &kt_type_double_array, &kt_type_ubyte_array,  &kt_type_ushort_array, &kt_type_uint_array,
    &kt_type_ulong_array};

/* The iterator class of an array of kind `array`, which `kt_is_array` has accepted. */
static const KType *kt_array_iterator_type(const KType *array) {
    for (unsigned at = 0; at < sizeof(kt_array_kinds) / sizeof(kt_array_kinds[0]); at++) {
        if (kt_array_kinds[at] == array) {
            return &kt_array_iterators[at];
        }
    }
    KT_FAIL("krusty: an iterator of an array of no known kind\n");
    return NULL;
}

const KType kt_type_chars_iterator = {
    KT_ANONYMOUS("kotlin.collections.CharIterator"),
    .instance_size = sizeof(KWalk),
    .reference_count = 1,
    .reference_offsets = kt_walk_offsets,
    .super = &kt_type_char_iterator,
    .vtable = kt_any_vtable,
    .vtable_length = 3,
    .interfaces = kt_iterator_interfaces,
    .interface_count = sizeof(kt_iterator_interfaces) / sizeof(KType *)};

kt_boolean kt_walk_is(KRef iterator) {
    if (iterator == NULL) {
        return false;
    }
    /* Whether the descriptor is an entry of `kt_array_iterators`, asked of the addresses as
       integers: C orders pointers only within one object. */
    uintptr_t offset = (uintptr_t)iterator->header.type - (uintptr_t)kt_array_iterators;
    return offset < sizeof(kt_array_iterators) || iterator->header.type == &kt_type_chars_iterator;
}

/* Whether a descriptor is one of the thirteen array shapes. */
static kt_boolean kt_is_array(const KType *type) {
    return type == &kt_type_array || type == &kt_type_byte_array || type == &kt_type_short_array
           || type == &kt_type_int_array || type == &kt_type_long_array
           || type == &kt_type_char_array || type == &kt_type_boolean_array
           || type == &kt_type_float_array || type == &kt_type_double_array
           || type == &kt_type_ubyte_array || type == &kt_type_ushort_array
           || type == &kt_type_uint_array || type == &kt_type_ulong_array;
}

static KRef kt_walk_of(const KType *type, KRef over) {
    KWalk *walk = (KWalk *)kt_gc_allocate(type, sizeof(KWalk));
    walk->over = over;
    walk->at = 0;
    walk->byte_at = 0;
    walk->trailing = 0;
    return (KRef)walk;
}

/* Whether the chars iterator has a unit left, and the next one. A `String` is walked from the
   place the iterator keeps, through the same decoder `compareTo` uses; anything else -- a builder,
   text the program wrote -- by index against its length, which is what Kotlin's own
   `CharSequence.iterator()` does and what sees a write made to a builder mid-walk. */
static kt_boolean kt_chars_has_next(const KWalk *walk) {
    if (walk->over->header.type == &kt_type_string) {
        return walk->trailing != 0 || walk->byte_at < walk->over->as.string.byte_length;
    }
    return walk->at < kt_string_length(walk->over);
}

/* The caller has asked `kt_chars_has_next` first. */
static kt_char kt_chars_next(KWalk *walk) {
    kt_int at = walk->at;
    walk->at = at + 1;
    if (walk->over->header.type != &kt_type_string) {
        return kt_string_get(walk->over, at);
    }
    KUnits units = kt_units_of(walk->over);
    units.at = walk->byte_at;
    units.pending = walk->trailing;
    kt_char unit = 0;
    (void)kt_units_next(&units, &unit);
    walk->byte_at = units.at;
    walk->trailing = (kt_char)units.pending;
    return unit;
}

/* One element of an array, boxed by the descriptor the ARRAY carries — the only thing that knows
   how wide the element is and how to read its bits.
   Every descriptor `kt_is_array` accepts is answered here by name and the chain ends in a failure
   rather than in a widest-element read: a descriptor this does not recognise is a routing mistake,
   and reading its element as a `Double` would take eight bytes from an array that may hold one. */
static KRef kt_array_element(KRef array, kt_int at) {
    const KType *type = array->header.type;
    const void *elements = (const void *)((const KArray *)kt_array_storage(array) + 1);
    if (type == &kt_type_array) {
        return ((KRef *)elements)[at];
    }
    if (type == &kt_type_byte_array) {
        return kt_box_byte(((const kt_byte *)elements)[at]);
    }
    if (type == &kt_type_short_array) {
        return kt_box_short(((const kt_short *)elements)[at]);
    }
    if (type == &kt_type_int_array) {
        return kt_box_int(((const kt_int *)elements)[at]);
    }
    if (type == &kt_type_long_array) {
        return kt_box_long(((const kt_long *)elements)[at]);
    }
    if (type == &kt_type_char_array) {
        return kt_box_char(((const kt_char *)elements)[at]);
    }
    if (type == &kt_type_boolean_array) {
        return kt_box_boolean(((const kt_boolean *)elements)[at]);
    }
    if (type == &kt_type_float_array) {
        return kt_box_float(((const kt_float *)elements)[at]);
    }
    if (type == &kt_type_double_array) {
        return kt_box_double(((const kt_double *)elements)[at]);
    }
    /* An unsigned array holds the signed array's bits; only the BOX differs, because it is the box
       that decides whether `toString` reads them as the maximum or as `-1`. */
    if (type == &kt_type_ubyte_array) {
        return kt_box_ubyte(((const kt_byte *)elements)[at]);
    }
    if (type == &kt_type_ushort_array) {
        return kt_box_ushort(((const kt_short *)elements)[at]);
    }
    if (type == &kt_type_uint_array) {
        return kt_box_uint(((const kt_int *)elements)[at]);
    }
    if (type == &kt_type_ulong_array) {
        return kt_box_ulong(((const kt_long *)elements)[at]);
    }
    KT_FAIL("krusty: this is not an array whose elements can be read\n");
    return NULL;
}

/* `xs.toList()` and `xs.reversed()` — a SNAPSHOT of an array's elements as a list. The snapshot is
   the point: Kotlin's own answer is a new list, so writing through the array afterwards leaves it
   as it was, and the corpus checks exactly that.

   The elements are filled one at a time rather than copied, because a List holds references and a
   primitive array does not: each element is boxed on the way in, which is what `IntArray.toList()`
   answering a `List<Int>` means. The destination array is a root across those allocations, in a
   local the conservative scan reads. */
static KRef kt_array_snapshot(KRef array, int reversed) {
    if (array == NULL) {
        kt_null_receiver();
        return NULL;
    }
    kt_int length = ((const KArray *)array)->length;
    KRef elements = kt_array_new(&kt_type_array, length);
    for (kt_int index = 0; index < length; index++) {
        KRef value = kt_array_element(array, reversed ? length - 1 - index : index);
        kt_elements_of(elements)[index] = value;
    }
    return kt_list_of(elements);
}

KRef kt_array_to_list(KRef array) { return kt_array_snapshot(array, 0); }

/* `xs.isEmpty()` / `xs.isNotEmpty()` on an ARRAY. The length is the whole of the question, and it
   is the same question for a reference array and a primitive one. */
kt_boolean kt_array_is_empty(KRef array) {
    if (array == NULL) {
        kt_null_receiver();
        return false;
    }
    return ((const KArray *)array)->length == 0;
}

kt_boolean kt_array_is_not_empty(KRef array) { return !kt_array_is_empty(array); }

/* `xs.toTypedArray()`: a reference `Array<T>` holding what the receiver walks.
   A collection's elements are already references — a primitive one is boxed the moment it enters a
   list — so this is a copy into a fresh array rather than a conversion of each. The SIZE is asked
   first and the array allocated before anything is read, so the walk fills a home that already
   exists. */
KRef kt_iterable_to_typed_array(KRef iterable) {
    KRef list = kt_iterable_to_list(iterable);
    /* A walk that raised answered no list, and its exception is the caller's to see. */
    if (kt_raised()) {
        return NULL;
    }
    kt_int length = kt_list_size(list);
    KRef array = kt_array_new(&kt_type_array, length);
    for (kt_int index = 0; index < length; index++) {
        kt_elements_of(array)[index] = kt_list_get(list, index);
    }
    return array;
}

KRef kt_array_reversed(KRef array) { return kt_array_snapshot(array, 1); }

/* `xs.reversedArray()`: a new ARRAY of the same element type, backwards.

   Unlike `reversed()`, which answers a LIST of boxes, this keeps the elements where they were — in
   an array wearing the receiver's own descriptor, so a primitive array stays primitive. The
   elements are copied as BYTES: the descriptor's stride is what says how wide one is, and copying
   by width is the one answer that serves a reference array and a `DoubleArray` alike. */
KRef kt_array_reversed_array(KRef array) {
    if (array == NULL) {
        kt_null_receiver();
        return NULL;
    }
    const KType *type = array->header.type;
    kt_int length = ((const KArray *)array)->length;
    KRef copy = kt_array_new(type, length);
    KRef source = kt_array_storage(array);
    KRef destination = kt_array_storage(copy);
    size_t stride = (size_t)source->header.type->element_size;
    const char *from = (const char *)((const KArray *)source + 1);
    char *to = (char *)((KArray *)destination + 1);
    for (kt_int index = 0; index < length; index++) {
        memcpy(to + (size_t)(length - 1 - index) * stride, from + (size_t)index * stride, stride);
    }
    return copy;
}

/* An annotation member's array, compared by CONTENT — `Arrays.equals`, which is what Kotlin gives
   an annotation instance's `equals` for an array member and what separates it from a data class's
   (that one compares arrays by identity).

   Each element is compared the way its BOX compares, so a `Float` or `Double` element uses the
   total order: NaN equals itself and the two zeroes are distinct. */
kt_boolean kt_array_content_equals(KRef left, KRef right) {
    if (left == right) {
        return true;
    }
    if (left == NULL || right == NULL) {
        return false;
    }
    kt_int length = ((const KArray *)left)->length;
    if (length != ((const KArray *)right)->length) {
        return false;
    }
    for (kt_int index = 0; index < length; index++) {
        kt_boolean equal = kt_equals(kt_array_element(left, index), kt_array_element(right, index));
        /* An element's `equals` that threw ends the comparison whatever it returned, as it ends
           `kt_list_equals`. */
        if (kt_raised()) {
            return false;
        }
        if (!equal) {
            return false;
        }
    }
    return true;
}

/* `Arrays.hashCode`: 1, then `31 * result + element.hashCode()` per element, a null element
   contributing 0 and a null array answering 0. The arithmetic is on the unsigned ring, because
   Kotlin's `Int` wraps where C's signed overflow is undefined. */
kt_int kt_array_content_hash_code(KRef array) {
    if (array == NULL) {
        return 0;
    }
    array = kt_array_storage(array);
    kt_int length = ((const KArray *)array)->length;
    uint32_t result = 1;
    for (kt_int index = 0; index < length; index++) {
        KRef element = kt_array_element(array, index);
        uint32_t hash = element == NULL ? 0u : (uint32_t)kt_hash_code(element);
        if (kt_raised()) {
            return 0;
        }
        result = result * 31u + hash;
    }
    return (kt_int)result;
}

/* `Arrays.toString`: `[a, b]`, and the text `null` for a null array. */
KRef kt_array_content_to_string(KRef array) {
    if (array == NULL) {
        return kt_string_utf8("null", 4);
    }
    KRef builder = kt_string_builder_new();
    kt_string_builder_append(builder, kt_string_utf8("[", 1));
    kt_int length = ((const KArray *)array)->length;
    for (kt_int index = 0; index < length; index++) {
        if (index != 0) {
            kt_string_builder_append(builder, kt_string_utf8(", ", 2));
        }
        kt_string_builder_append(builder, kt_array_element(array, index));
        /* The append leaves the builder alone when the element's `toString` throws, but the walk
           has to end there too, or the elements after it are rendered. */
        if (kt_raised()) {
            return NULL;
        }
    }
    kt_string_builder_append(builder, kt_string_utf8("]", 1));
    return kt_to_string(builder);
}

/* Whether a walk reads a `CharSequence` the PROGRAM implements. Such a walk steps the way Kotlin's
   own `CharIterator` does: `hasNext` asks `length`, and `next` is `get(index++)` and nothing more,
   so an index past the end is the program's `get` to answer. Asking `length` again before each
   read would call the program's getter twice per element, which it can observe. */
static kt_boolean kt_walk_reads_program_text(KRef iterator) {
    return iterator->header.type == &kt_type_chars_iterator &&
           KT_WALK(((const KWalk *)iterator)->over->header.type, walk_length) != NULL;
}

kt_boolean kt_walk_has_next(KRef iterator) {
    const KWalk *walk = (const KWalk *)iterator;
    if (iterator->header.type == &kt_type_chars_iterator) {
        return kt_chars_has_next(walk);
    }
    return walk->at < kt_length_of(walk->over);
}

/* `next()` on an exhausted array or string iterator, which raises and answers whether it did.

   An array's raises what Kotlin/Native's `ArrayIterator` (and `IntArrayIterator` and kin) raises,
   `NoSuchElementException`, with the JVM's message: `Index 1 out of bounds for length 1` for the
   second `next()` of a one-element array, where Kotlin/Native's is the index alone. A string's is
   Kotlin's `CharSequence.iterator()`, whose `next()` is `get(index++)` with no check of its own, so
   it raises what reading the text past its end raises -- `s[s.length]`'s out-of-bounds exception --
   and never `NoSuchElementException`; and the index moves on before the read raises, so a second
   `next()` asks for the index after. Text the PROGRAM implements is asked its own `get` instead, by
   the caller. */
static kt_boolean kt_walk_exhausted(KRef iterator) {
    if (kt_walk_reads_program_text(iterator) || kt_walk_has_next(iterator)) {
        return false;
    }
    KWalk *walk = (KWalk *)iterator;
    if (iterator->header.type == &kt_type_chars_iterator) {
        kt_int at = walk->at;
        /* On the unsigned ring: a program that catches every failure can ask forever. */
        walk->at = (kt_int)((uint32_t)at + 1u);
        (void)kt_string_get(walk->over, at);
        return true;
    }
    KRef message = kt_string_plus(kt_string_utf8("Index ", 6), kt_box_int(walk->at));
    message = kt_string_plus(message, kt_string_utf8(" out of bounds for length ", 26));
    message = kt_string_plus(message, kt_box_int(kt_length_of(walk->over)));
    kt_throw(kt_throwable_new(&kt_type_no_such_element_exception, message));
    return true;
}

/* The element as the 64 bits the narrow iterator protocol carries. A REFERENCE array's element is
   not a number and must never arrive here: an `Array<T>`'s iterator has the static type
   `Iterator<T>`, which routes to the general dispatch instead, so reaching this with one means the
   routing above went wrong rather than that a pointer should be returned as an integer. */
kt_long kt_walk_next_long(KRef iterator) {
    KWalk *walk = (KWalk *)iterator;
    if (kt_walk_exhausted(iterator)) {
        return 0;
    }
    if (iterator->header.type == &kt_type_chars_iterator) {
        return kt_chars_next(walk);
    }
    kt_int at = walk->at;
    walk->at = at + 1;
    const KType *type = walk->over->header.type;
    const void *elements = (const void *)((const KArray *)kt_array_storage(walk->over) + 1);
    if (type == &kt_type_byte_array) {
        return ((const kt_byte *)elements)[at];
    }
    if (type == &kt_type_short_array) {
        return ((const kt_short *)elements)[at];
    }
    if (type == &kt_type_int_array) {
        return ((const kt_int *)elements)[at];
    }
    if (type == &kt_type_long_array) {
        return ((const kt_long *)elements)[at];
    }
    if (type == &kt_type_char_array) {
        return ((const kt_char *)elements)[at];
    }
    if (type == &kt_type_boolean_array) {
        return ((const kt_boolean *)elements)[at];
    }
    /* The unsigned widths, read through their own C types so the 64 bits this protocol carries hold
       the VALUE and not its sign extension: a `UByteArray`'s `255u` arrives as 255, where a signed
       read of the same byte would arrive as -1 and render that way anywhere the consumer widens
       before it narrows again. */
    if (type == &kt_type_ubyte_array) {
        return ((const uint8_t *)elements)[at];
    }
    if (type == &kt_type_ushort_array) {
        return ((const uint16_t *)elements)[at];
    }
    if (type == &kt_type_uint_array) {
        return ((const uint32_t *)elements)[at];
    }
    if (type == &kt_type_ulong_array) {
        return (kt_long)((const uint64_t *)elements)[at];
    }
    KT_FAIL("krusty: this iterator does not answer a number\n");
    return 0;
}

/* ---- withIndex ------------------------------------------------------------------------------ */

/* `IndexedValue(index, value)`, Kotlin's own data class. Only `value` is a reference; the index is
   an `Int` and the collector is told so. */
typedef struct KIndexedValue {
    KObjectHeader header;
    KRef value;
    kt_int index;
} KIndexedValue;

static const uint32_t kt_indexed_value_offsets[] = {offsetof(KIndexedValue, value)};

static kt_boolean kt_indexed_value_equals(KRef self, KRef other);
static kt_int kt_indexed_value_hash_code(KRef self);
static KRef kt_indexed_value_to_string(KRef self);

static const kt_fn kt_indexed_value_vtable[] = {(kt_fn)kt_indexed_value_equals,
                                                (kt_fn)kt_indexed_value_hash_code,
                                                (kt_fn)kt_indexed_value_to_string};

const KType kt_type_indexed_value = {
    KT_NAMED("kotlin.collections.", "IndexedValue"),
    .instance_size = sizeof(KIndexedValue),
    .reference_count = 1,
    .reference_offsets = kt_indexed_value_offsets,
    .super = &kt_type_any,
    .vtable = kt_indexed_value_vtable,
    .vtable_length = 3};

KRef kt_indexed_value(kt_int index, KRef value) {
    /* `value` stays in the parameter across the allocation: it is its root. */
    KIndexedValue *indexed =
        (KIndexedValue *)kt_gc_allocate(&kt_type_indexed_value, sizeof(KIndexedValue));
    indexed->index = index;
    indexed->value = value;
    return (KRef)indexed;
}

kt_int kt_indexed_value_index(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return 0;
    }
    return ((const KIndexedValue *)self)->index;
}

KRef kt_indexed_value_value(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return NULL;
    }
    return ((const KIndexedValue *)self)->value;
}

/* A data class: equal by its components, which is what a program comparing two of them means. */
static kt_boolean kt_indexed_value_equals(KRef self, KRef other) {
    if (other == NULL || other->header.type != &kt_type_indexed_value) {
        return 0;
    }
    const KIndexedValue *mine = (const KIndexedValue *)self;
    const KIndexedValue *theirs = (const KIndexedValue *)other;
    if (mine->index != theirs->index) {
        return 0;
    }
    /* The value's `equals` is the program's and may throw; what it returned then is no answer. */
    kt_boolean equal = kt_equals(mine->value, theirs->value);
    return !kt_raised() && equal;
}

static kt_int kt_indexed_value_hash_code(KRef self) {
    const KIndexedValue *indexed = (const KIndexedValue *)self;
    /* The value's `hashCode` may throw, and its answer is then no hash to fold in. */
    kt_int value_hash = kt_hash_code(indexed->value);
    if (kt_raised()) {
        return 0;
    }
    /* On the unsigned ring, as `kt_list_hash_code` computes: Kotlin's `Int` wraps, and C's signed
       overflow is undefined rather than a wrap. */
    return (kt_int)((uint32_t)indexed->index * 31u + (uint32_t)value_hash);
}

static KRef kt_indexed_value_to_string(KRef self) {
    const KIndexedValue *indexed = (const KIndexedValue *)self;
    KRef text = kt_string_utf8("IndexedValue(index=", 19);
    text = kt_string_plus(text, kt_to_string(kt_box_int(indexed->index)));
    text = kt_string_plus(text, kt_string_utf8(", value=", 8));
    KRef rendered = kt_to_string(indexed->value);
    /* A value whose `toString` threw has no text, and `kt_string_plus` would render its NULL answer
       as `null`; the rendering ends with the exception instead. */
    if (kt_raised()) {
        return NULL;
    }
    text = kt_string_plus(text, rendered);
    return kt_string_plus(text, kt_string_utf8(")", 1));
}

/* What `withIndex()` answers: the source iterable, kept until somebody asks it for an iterator.
   Lazy, because Kotlin's is and because the loop that consumes it may stop early. */
typedef struct KWithIndex {
    KObjectHeader header;
    KRef source;
} KWithIndex;

static const uint32_t kt_with_index_offsets[] = {offsetof(KWithIndex, source)};

const KType kt_type_with_index = {
    KT_NAMED("kotlin.collections.", "IndexingIterable"),
    .instance_size = sizeof(KWithIndex),
    .reference_count = 1,
    .reference_offsets = kt_with_index_offsets,
    .super = &kt_type_any,
    .vtable = kt_any_vtable,
    .vtable_length = 3,
    .interfaces = kt_iterable_bases,
    .interface_count = sizeof(kt_iterable_bases) / sizeof(KType *)};

/* What `asSequence()` answers: the source iterable, kept until somebody asks it for an iterator.

   The same shape as `withIndex()` above and lazy for the same reason, but its own type — because
   what separates a `Sequence` from an `Iterable` here is which members may be asked of it. Every
   walk this runtime has is EAGER, and an eager `map` on a sequence is not Kotlin's: the transform
   would run for every element where Kotlin runs it per element consumed, which a side effect sees
   and an endless sequence never survives. So a sequence is offered only the members whose answer is
   the same either way — its iterator, and the lazy `withIndex` — and the rest decline at the call
   site, where the type the program named is still in sight.

   `equals` and `hashCode` are IDENTITY, which is what Kotlin answers: `Sequence` declares neither,
   so two sequences over the same elements are different objects and stay that way. */
typedef struct KSequence {
    KObjectHeader header;
    KRef source;
} KSequence;

static const uint32_t kt_sequence_offsets[] = {offsetof(KSequence, source)};

const KType kt_type_sequence = {
    KT_ANONYMOUS("kotlin.sequences.Sequence"),
    .instance_size = sizeof(KSequence),
    .reference_count = 1,
    .reference_offsets = kt_sequence_offsets,
    .super = &kt_type_any,
    .vtable = kt_any_vtable,
    .vtable_length = 3};

KRef kt_sequence_of(KRef source) {
    KSequence *wrapper = (KSequence *)kt_gc_allocate(&kt_type_sequence, sizeof(KSequence));
    wrapper->source = source;
    return (KRef)wrapper;
}

kt_boolean kt_is_sequence(KRef value) {
    return value != NULL && value->header.type == &kt_type_sequence;
}

/* The iterator it hands out: the source's own, plus the count. */
typedef struct KIndexingIterator {
    KObjectHeader header;
    KRef source;
    /* The next index, on the unsigned ring; see `kt_counter_overflowed`. */
    uint32_t at;
} KIndexingIterator;

static const uint32_t kt_indexing_iterator_offsets[] = {offsetof(KIndexingIterator, source)};

const KType kt_type_indexing_iterator = {
    KT_NAMED("kotlin.collections.", "IndexingIterator"),
    .instance_size = sizeof(KIndexingIterator),
    .reference_count = 1,
    .reference_offsets = kt_indexing_iterator_offsets,
    .super = &kt_type_any,
    .vtable = kt_any_vtable,
    .vtable_length = 3,
    .interfaces = kt_iterator_interfaces,
    .interface_count = sizeof(kt_iterator_interfaces) / sizeof(KType *)};

KRef kt_iterable_with_index(KRef iterable) {
    KWithIndex *wrapper = (KWithIndex *)kt_gc_allocate(&kt_type_with_index, sizeof(KWithIndex));
    wrapper->source = iterable;
    return (KRef)wrapper;
}

/* `kt_iterable_iterator` for a `for` loop's own iterator, which only the loop's `hasNext()` and
   `next()` ever see: one of the runtime's lists is walked by an iterator the caller keeps in its
   frame (`frame` holds 32 bytes, aligned to 8), so the loop allocates nothing. The
   frame is scanned with the rest of the stack, which keeps the list alive. Anything else is walked
   as `kt_iterable_iterator` does, because only this runtime's list iterators are known never to let
   themselves out. */
KRef kt_iterable_iterator_in_frame(void *frame, KRef iterable) {
    if (iterable != NULL && kt_is_runtime_list(iterable)) {
        KListIterator *iterator = (KListIterator *)frame;
        iterator->header.type = kt_list_iterator_type_of(iterable);
        kt_list_iterator_fill(iterator, iterable);
        return (KRef)iterator;
    }
    return kt_iterable_iterator(iterable);
}

KRef kt_iterable_iterator(KRef iterable) {
    /* Either list shape: the one list iterator serves both, because its cursor is an index and the
       bound it compares against is `kt_list_size`, which both answer. */
    if (iterable != NULL
        && (kt_is_runtime_list(iterable))) {
        return kt_list_iterator(iterable);
    }
    if (iterable != NULL && kt_is_array(iterable->header.type)) {
        return kt_walk_of(kt_array_iterator_type(iterable->header.type), iterable);
    }
    /* Either text shape: the chars iterator reads its element through `kt_string_get` and its
       bound through `kt_string_length`, and both answer for a string and for a builder. */
    if (iterable != NULL
        && (iterable->header.type == &kt_type_string || kt_is_string_builder(iterable))) {
        return kt_walk_of(&kt_type_chars_iterator, iterable);
    }
    /* A SEQUENCE is walked as its source: that is the whole of what the wrapper holds, and asking
       it for an iterator is the one member Kotlin's `Sequence` declares. */
    if (kt_is_sequence(iterable)) {
        return kt_iterable_iterator(((const KSequence *)iterable)->source);
    }
    if (iterable != NULL && iterable->header.type == &kt_type_with_index) {
        KRef source = kt_iterable_iterator(((const KWithIndex *)iterable)->source);
        KIndexingIterator *counting = (KIndexingIterator *)kt_gc_allocate(
            &kt_type_indexing_iterator, sizeof(KIndexingIterator));
        counting->source = source;
        counting->at = kt_walk_counter_origin;
        return (KRef)counting;
    }
    /* A class of the PROGRAM that implements `kotlin.collections.Iterable`: its own `iterator()`,
       at the slot its descriptor records. The maps, sets and views of `krusty_maps.c` answer here
       too, through the walk defined beside them, and a map walks its entries, which is what
       Kotlin's `Map.iterator()` extension answers and what `for ((k, v) in m)` destructures. Last,
       so that nothing this runtime makes is reached through a dispatch when its own shape already
       answered. */
    if (iterable != NULL && KT_WALK(iterable->header.type, walk_iterator) != NULL) {
        return KT_WALK(iterable->header.type, walk_iterator)(iterable);
    }
    /* Text the PROGRAM wrote is walked the way this runtime's own text is: by index, against the
       length. `kt_string_length` and `kt_string_get` reach its own members, so the chars iterator
       needs no case of its own. */
    if (iterable != NULL && KT_WALK(iterable->header.type, walk_length) != NULL) {
        return kt_walk_of(&kt_type_chars_iterator, iterable);
    }
    return kt_range_iterator(iterable);
}

kt_boolean kt_iterator_has_next(KRef iterator) {
    if (kt_is_list_iterator(iterator)) {
        return kt_list_iterator_has_next(iterator);
    }
    if (kt_walk_is(iterator)) {
        return kt_walk_has_next(iterator);
    }
    if (iterator != NULL && iterator->header.type == &kt_type_indexing_iterator) {
        return kt_iterator_has_next(((const KIndexingIterator *)iterator)->source);
    }
    if (iterator != NULL && KT_WALK(iterator->header.type, walk_has_next) != NULL) {
        return KT_WALK(iterator->header.type, walk_has_next)(iterator);
    }
    return kt_range_iterator_has_next(iterator);
}

/* Whether a walk has another element. A program's `iterator()` and `hasNext()` are the program's
   code and may throw, and a throw comes back with a placeholder — a NULL or a stray object for an
   iterator, a `true` or a `false` for `hasNext` — that no walk may act on: a `true` would go on to
   `next` and into the program again, a `false` would end the walk as if it were complete, and
   either would let a later raise overwrite the exception in flight. So this answers false once an
   exception is pending, whether it came from the `iterator()` that made `iterator` or from this
   `hasNext`, and it never asks a placeholder iterator anything. A walk that stops on false asks
   `kt_raised` before it answers anything of its own. */
static kt_boolean kt_more(KRef iterator) {
    if (kt_raised()) {
        return false;
    }
    kt_boolean more = kt_iterator_has_next(iterator);
    return !kt_raised() && more;
}

/* Call a one-argument function value. The second place the runtime calls back into emitted code,
   through the function protocol's stub of its operand count; see `krusty_rt.h`. */
static KRef kt_invoke_one(KRef function, KRef argument) {
    if (function == NULL) {
        KT_FAIL("krusty: a function value was expected here\n");
    }
    return kt_itf__1_function_1(function, argument);
}

/* How many elements an iterable will yield. Only the two this runtime has are askable, and the
   descriptor says which — a range's count is its bounds, a list's is its array's length.

   `map` needs this because it answers a LIST, and a list is an array with a header: there is one
   allocation, sized once, rather than a buffer that grows. It asks only for a receiver its
   transform cannot change; a mutable one is walked by its iterator (see `kt_iterable_map`). */
static kt_int kt_iterable_size(KRef iterable) {
    if (iterable == NULL) {
        kt_null_receiver();
        return 0;
    }
    if (kt_is_runtime_list(iterable)) {
        return kt_list_size(iterable);
    }
    kt_int held = kt_map_collection_size(iterable);
    if (held >= 0) {
        return held;
    }
    if (kt_is_array(iterable->header.type)) {
        return kt_length_of(iterable);
    }
    /* A `String` never changes, so its length is its walk's. A builder's walk asks the CURRENT
       length before every step, as Kotlin's `CharSequence.iterator()` does, and a transform that
       writes to the builder it maps changes that; it has no size to give ahead of the walk. */
    if (iterable->header.type == &kt_type_string) {
        return kt_string_length(iterable);
    }
    if (!kt_is_range(iterable)) {
        /* A collection of the PROGRAM's, which this side reaches only through its iterator: its
           count is not a question the descriptor answers, and walking it to find out would walk
           it twice. -1 says so, and the one caller sizes its result as it goes instead. */
        return -1;
    }
    /* How many elements the WALK yields, which is not `last - first + 1` unless the step is 1 and
       the walk ascends: a descending `3 downTo 1` has `first` above `last`, and `1..9 step 3`
       yields 3 elements, not 7.

       `kt_range_empty` already answers emptiness for either direction and at the bounds' own
       signedness, so the count below never divides for a walk that yields nothing.

       The span is taken on the RING, as two's-complement subtraction, for the reason
       `kt_range_last_element` states about forming a distance: `Long.MIN_VALUE..Long.MAX_VALUE`
       spans more than a `kt_long` holds, and the signed subtraction wraps. At 64 bits unsigned it
       is exact -- and exact for an unsigned range's bounds above 2^63 by the same token. A span
       that large cannot be collected anyway, which the cap below still says. `last` is already the
       last element REACHED, so the span divides by the step exactly. */
    const KRange *bounds = (const KRange *)iterable;
    if (kt_range_empty(bounds)) {
        return 0;
    }
    kt_long step = bounds->step;
    uint64_t span = step > 0 ? (uint64_t)bounds->last - (uint64_t)bounds->first
                             : (uint64_t)bounds->first - (uint64_t)bounds->last;
    uint64_t magnitude = step > 0 ? (uint64_t)step : (uint64_t)0 - (uint64_t)step;
    /* The count is the number of steps plus one, and the cap is tested on the STEPS: the full
       64-bit span with a step of one is 2^64 - 1 steps, and adding the one wraps the count to zero,
       which would pass the cap and collect the whole range as an empty list. */
    uint64_t steps = span / magnitude;
    if (steps >= (uint64_t)INT32_MAX) {
        KT_FAIL("krusty: a range too long to collect\n");
    }
    return (kt_int)(steps + 1u);
}

/* `xs.map { … }`: one new list, the transform applied to each element in order.

   The result list is built BEFORE the loop so that it, and through it the array, is a root across
   every call the loop makes — each of which may collect, and each of which may allocate whatever
   the transform returns. Elements already written are traced through the array like any other
   reference, so there is nothing to defer and no barrier to write. */
static KRef kt_frozen(KRef growing, kt_boolean reversed);

KRef kt_iterable_map(KRef iterable, KRef transform) {
    kt_int size = kt_iterable_size(iterable);
    if (kt_raised()) {
        return NULL;
    }
    if (size < 0 || kt_is_mutable_list(iterable) || kt_is_set(iterable) || kt_is_map(iterable)) {
        /* A receiver whose count is not known without walking it (see `kt_iterable_size`), or one
           the transform can change while it is walked. Kotlin's `map` is a `for` loop over the
           receiver's iterator, so it asks `hasNext()` before every element and the iterator
           notices a change: a transform that appends to a one-element list makes the walk go on to
           a `next()` that raises `ConcurrentModificationException`, where a walk of the size
           taken first would stop after one element with nothing raised. The result grows rather
           than being sized once, which costs a copy or two and keeps the walk single — and a
           walk's side effects are what a program can see. */
        KRef growing = kt_mutable_list_new();
        KRef walk = kt_iterable_iterator(iterable);
        while (kt_more(walk)) {
            KRef element = kt_iterator_next(walk);
            if (kt_raised()) {
                return NULL;
            }
            KRef mapped = kt_invoke_one(transform, element);
            if (kt_raised()) {
                return NULL;
            }
            kt_mutable_list_add(growing, mapped);
        }
        if (kt_raised()) {
            return NULL;
        }
        return kt_frozen(growing, 0);
    }
    KRef elements = kt_array_new(&kt_type_array, size);
    KRef result = kt_list_of(elements);
    KRef iterator = kt_iterable_iterator(iterable);
    for (kt_int i = 0; i < size; i++) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return NULL;
        }
        KRef mapped = kt_invoke_one(transform, element);
        if (kt_raised()) {
            return NULL;
        }
        kt_elements_of(elements)[i] = mapped;
    }
    return result;
}

KRef kt_iterable_join_to_string(KRef iterable) {
    KRef separator = kt_string_utf8(", ", 2);
    KRef joined = kt_string_utf8("", 0);
    KRef iterator = kt_iterable_iterator(iterable);
    kt_boolean first = 1;
    while (kt_more(iterator)) {
        if (!first) {
            joined = kt_string_plus(joined, separator);
        }
        first = 0;
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return NULL;
        }
        /* `kt_to_string` and not the element itself: `joinToString` renders each element the way
           `"$element"` would, through whatever `toString` the element's own type answers with. A
           `toString` that threw ends the join where it threw, as Kotlin's loop does: its answer is
           no text to append, and no later element is rendered. */
        KRef rendered = kt_to_string(element);
        if (kt_raised()) {
            return NULL;
        }
        joined = kt_string_plus(joined, rendered);
    }
    if (kt_raised()) {
        return NULL;
    }
    return joined;
}

/* `xs.forEach { … }`: the same walk with nothing kept, and so nothing to size. */
void kt_iterable_for_each(KRef iterable, KRef action) {
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return;
        }
        (void)kt_invoke_one(action, element);
        if (kt_raised()) {
            return;
        }
    }
}

/* A function value of TWO parameters, called the way `kt_invoke_one` calls one of one. */
static KRef kt_invoke_two(KRef function, KRef first, KRef second) {
    if (function == NULL) {
        KT_FAIL("krusty: a function value was expected here\n");
    }
    return kt_itf__1_function_2(function, first, second);
}

/* Whether a predicate answered true for an element. The answer arrives BOXED, because a function
   value's `invoke` hands back a reference whatever its declared return type is.

   A predicate that threw answered NULL, which is no Boolean to unbox: this answers false for it,
   and every caller asks `kt_raised` before it reads anything into the answer. */
static kt_boolean kt_holds(KRef predicate, KRef element) {
    KRef answer = kt_invoke_one(predicate, element);
    if (kt_raised()) {
        return 0;
    }
    return kt_unbox_boolean(answer);
}

/* The next element of a walk and whether the predicate holds for it, or false when either raised --
   which `kt_raised` then tells the caller. The shared step of every walk below that asks a
   predicate. */
static kt_boolean kt_next_holds(KRef iterator, KRef predicate, KRef *element) {
    *element = kt_iterator_next(iterator);
    if (kt_raised()) {
        return 0;
    }
    return kt_holds(predicate, *element);
}

/* `xs.any { … }`, `xs.all { … }` and `xs.none { … }` — one walk, three readings of it. Each stops
   at the first element that settles the question, which is Kotlin's own promise and is observable
   through a predicate with a side effect. */
kt_boolean kt_iterable_any(KRef iterable, KRef predicate) {
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = NULL;
        if (kt_next_holds(iterator, predicate, &element)) {
            return 1;
        }
        if (kt_raised()) {
            return 0;
        }
    }
    return 0;
}

kt_boolean kt_iterable_all(KRef iterable, KRef predicate) {
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = NULL;
        if (!kt_next_holds(iterator, predicate, &element)) {
            return 0;
        }
    }
    return !kt_raised();
}

/* `none` is `any` negated, but not its placeholder: after a raise `any` answers false, which
   negated would be a `true` nobody computed. */
kt_boolean kt_iterable_none(KRef iterable, KRef predicate) {
    kt_boolean any = kt_iterable_any(iterable, predicate);
    return !kt_raised() && !any;
}

/* `xs.any()` and `xs.none()` with no predicate: whether the walk yields anything at all. */
kt_boolean kt_iterable_is_not_empty(KRef iterable) {
    return kt_more(kt_iterable_iterator(iterable));
}

kt_boolean kt_iterable_is_empty(KRef iterable) {
    kt_boolean not_empty = kt_iterable_is_not_empty(iterable);
    return !kt_raised() && !not_empty;
}

/* `xs.count()` walks rather than reading a size: `count` is declared over `Iterable`, and the
   walk is the only thing every iterable has. */
kt_int kt_iterable_count(KRef iterable) {
    KRef iterator = kt_iterable_iterator(iterable);
    uint32_t counted = kt_walk_counter_origin;
    while (kt_more(iterator)) {
        (void)kt_iterator_next(iterator);
        if (kt_raised() || kt_counter_overflowed(++counted, KT_COUNTS_ELEMENTS)) {
            return 0;
        }
    }
    return kt_raised() ? 0 : (kt_int)counted;
}

kt_int kt_iterable_count_matching(KRef iterable, KRef predicate) {
    KRef iterator = kt_iterable_iterator(iterable);
    uint32_t counted = kt_walk_counter_origin;
    while (kt_more(iterator)) {
        KRef element = NULL;
        kt_boolean holds = kt_next_holds(iterator, predicate, &element);
        if (kt_raised() || (holds && kt_counter_overflowed(++counted, KT_COUNTS_ELEMENTS))) {
            return 0;
        }
    }
    return kt_raised() ? 0 : (kt_int)counted;
}

/* Every element a walk yields, collected without asking the iterable for a SIZE.

   Not every iterable has one to give: `withIndex()` answers a lazy object that only knows how to
   walk, and a filter's answer is shorter than its source by definition. The buffer is the growable
   list the runtime already has, which doubles; the answer is a READ-ONLY list over an array of
   exactly the right length, because a read-only list IS its array and nothing may see a spare
   slot. */
static KRef kt_frozen(KRef growing, kt_boolean reversed) {
    kt_int size = kt_list_size(growing);
    KRef elements = kt_array_new(&kt_type_array, size);
    /* Built before the copy so the array is a root through it; `growing` is one in this frame. */
    KRef result = kt_list_of(elements);
    for (kt_int at = 0; at < size; at++) {
        kt_elements_of(elements)[reversed ? size - 1 - at : at] = kt_list_get(growing, at);
    }
    return result;
}

/* `xs.filter { … }` and `xs.filterNot { … }`.

   The predicate is asked once per element, which counting first and filling second would not
   manage — a predicate may have a side effect, and Kotlin asks it once.

   `keep` is what the predicate must answer for an element to survive, so one walk serves both
   names. */
static KRef kt_iterable_filtered(KRef iterable, KRef predicate, kt_boolean keep) {
    KRef growing = kt_mutable_list_new();
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = NULL;
        kt_boolean holds = kt_next_holds(iterator, predicate, &element);
        if (kt_raised()) {
            return NULL;
        }
        if (holds == keep) {
            kt_mutable_list_add(growing, element);
        }
    }
    if (kt_raised()) {
        return NULL;
    }
    return kt_frozen(growing, 0);
}

KRef kt_iterable_filter(KRef iterable, KRef predicate) {
    return kt_iterable_filtered(iterable, predicate, 1);
}

KRef kt_iterable_filter_not(KRef iterable, KRef predicate) {
    return kt_iterable_filtered(iterable, predicate, 0);
}

KRef kt_iterable_first(KRef iterable) {
    KRef iterator = kt_iterable_iterator(iterable);
    if (kt_more(iterator)) {
        return kt_iterator_next(iterator);
    }
    if (kt_raised()) {
        return NULL;
    }
    kt_throw(kt_throwable_new(
        &kt_type_no_such_element_exception,
        kt_string_utf8("Collection is empty.", 20)));
    return NULL;
}

KRef kt_iterable_last(KRef iterable) {
    KRef iterator = kt_iterable_iterator(iterable);
    KRef found = NULL;
    kt_boolean any = 0;
    while (kt_more(iterator)) {
        found = kt_iterator_next(iterator);
        if (kt_raised()) {
            return NULL;
        }
        any = 1;
    }
    if (kt_raised()) {
        return NULL;
    }
    if (!any) {
        kt_throw(kt_throwable_new(
            &kt_type_no_such_element_exception,
            kt_string_utf8("Collection is empty.", 20)));
        return NULL;
    }
    return found;
}

/* `xs.first { … }` and `xs.firstOrNull { … }`. Kotlin raises `NoSuchElementException` when nothing
   matches, with its own wording; the raise is followed by a RETURN, because `kt_throw` records the
   exception for the call site and comes back. */
KRef kt_iterable_first_or_null(KRef iterable, KRef predicate) {
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = NULL;
        if (kt_next_holds(iterator, predicate, &element)) {
            return element;
        }
        if (kt_raised()) {
            return NULL;
        }
    }
    return NULL;
}

KRef kt_iterable_first_matching(KRef iterable, KRef predicate) {
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = NULL;
        if (kt_next_holds(iterator, predicate, &element)) {
            return element;
        }
        /* The predicate's own exception, which must not be replaced by the one below. */
        if (kt_raised()) {
            return NULL;
        }
    }
    /* Nor the exception an `iterator()` or `hasNext()` of the program's threw. */
    if (kt_raised()) {
        return NULL;
    }
    kt_throw(kt_throwable_new(
        &kt_type_no_such_element_exception,
        kt_string_utf8("Collection contains no element matching the predicate.", 54)));
    return NULL;
}

/* `xs.last { … }`: the LAST match, so the whole walk runs. */
KRef kt_iterable_last_matching(KRef iterable, KRef predicate) {
    KRef iterator = kt_iterable_iterator(iterable);
    KRef found = NULL;
    kt_boolean any = 0;
    while (kt_more(iterator)) {
        KRef element = NULL;
        kt_boolean holds = kt_next_holds(iterator, predicate, &element);
        if (kt_raised()) {
            return NULL;
        }
        if (holds) {
            found = element;
            any = 1;
        }
    }
    if (kt_raised()) {
        return NULL;
    }
    if (!any) {
        kt_throw(kt_throwable_new(
            &kt_type_no_such_element_exception,
            kt_string_utf8("Collection contains no element matching the predicate.", 54)));
        return NULL;
    }
    return found;
}

/* `xs.fold(initial) { acc, e -> … }`: the accumulator threaded through the walk. */
KRef kt_iterable_fold(KRef iterable, KRef initial, KRef operation) {
    KRef accumulator = initial;
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return NULL;
        }
        accumulator = kt_invoke_two(operation, accumulator, element);
        if (kt_raised()) {
            return NULL;
        }
    }
    return kt_raised() ? NULL : accumulator;
}

/* `xs.forEachIndexed { i, e -> … }`. The index is BOXED on the way in, because a function value
   takes references; the lambda's own prologue unboxes it. */
void kt_iterable_for_each_indexed(KRef iterable, KRef action) {
    KRef iterator = kt_iterable_iterator(iterable);
    uint32_t index = kt_walk_counter_origin;
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised() || kt_counter_overflowed(index, KT_COUNTS_INDICES)) {
            return;
        }
        (void)kt_invoke_two(action, kt_box_int((kt_int)index), element);
        if (kt_raised()) {
            return;
        }
        index++;
    }
}

/* `xs.toList()` and `xs.reversed()` over an ITERABLE: a snapshot of its elements, in order or
   backwards. The array version of both is `kt_array_to_list`/`kt_array_reversed`; this one walks,
   which is what a range and a lazy `withIndex()` need. */
static KRef kt_iterable_snapshot(KRef iterable, kt_boolean reversed) {
    /* An iterable that knows its count is copied once into an array of exactly that size: no growing
       buffer, and no second copy out of it. Walking it runs no program code (a program's own iterable
       answers no size), so the count cannot change under the walk. */
    kt_int size = kt_iterable_size(iterable);
    if (kt_raised()) {
        return NULL;
    }
    if (size >= 0) {
        KRef elements = kt_array_new(&kt_type_array, size);
        KRef result = kt_list_of(elements);
        KRef walk = kt_iterable_iterator(iterable);
        for (kt_int at = 0; at < size; at++) {
            KRef element = kt_iterator_next(walk);
            if (kt_raised()) {
                return NULL;
            }
            kt_elements_of(elements)[reversed ? size - 1 - at : at] = element;
        }
        return result;
    }
    KRef growing = kt_mutable_list_new();
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return NULL;
        }
        kt_mutable_list_add(growing, element);
    }
    if (kt_raised()) {
        return NULL;
    }
    return kt_frozen(growing, reversed);
}

KRef kt_iterable_to_list(KRef iterable) { return kt_iterable_snapshot(iterable, 0); }

/* A reference array of `length` elements that starts with the first `count` of `elements`. */
static KRef kt_references_resized(KRef elements, kt_int count, kt_int length) {
    KRef resized = kt_array_new(&kt_type_array, length);
    memcpy(kt_elements_of(resized), kt_elements_of(elements), (size_t)count * sizeof(KRef));
    return resized;
}

/* `Iterable<T>.toList()` where the program did not ask for the standard library's body. Kotlin
   promises a list of the receiver's elements and nothing about its class. A list this runtime made
   read-only over an array of its own has no writer left, so it is its own snapshot; a view of an
   array the program holds is copied as an array is; a growable list is copied once, into
   storage of its exact size; a set and a range of a list are read into storage of their size;
   everything else is walked into an array that grows. */
KRef kt_iterable_read_only_list(KRef iterable) {
    if (iterable == NULL) {
        kt_null_receiver();
        return NULL;
    }
    if (iterable->header.type == &kt_type_list) {
        return iterable;
    }
    if (iterable->header.type == &kt_type_mutable_list) {
        kt_int size = ((const KMutableList *)iterable)->size;
        KRef elements = kt_array_new(&kt_type_array, size);
        /* Built before the copy so the array is a root through it. */
        KRef result = kt_list_of(elements);
        /* Through the list's own reader: only it knows how the list stores an element. */
        for (kt_int at = 0; at < size; at++) {
            kt_elements_of(elements)[at] = kt_list_get(iterable, at);
        }
        return result;
    }
    if (iterable->header.type == &kt_type_array_view_list) {
        kt_int size = kt_list_size(iterable);
        KRef elements = kt_array_new(&kt_type_array, size);
        KRef result = kt_list_of(elements);
        memcpy(kt_elements_of(elements), kt_elements_of(((const KList *)iterable)->elements),
               (size_t)size * sizeof(KRef));
        return result;
    }
    /* A set or a view of a map knows its size, so its elements go straight into their storage. */
    kt_int size = kt_is_map(iterable) ? -1 : kt_map_collection_size(iterable);
    if (size >= 0) {
        KRef elements = kt_array_new(&kt_type_array, size);
        KRef result = kt_list_of(elements);
        KRef iterator = kt_iterable_iterator(iterable);
        for (kt_int at = 0; at < size && kt_more(iterator); at++) {
            KRef element = kt_iterator_next(iterator);
            if (kt_raised()) {
                return NULL;
            }
            kt_elements_of(elements)[at] = element;
        }
        return kt_raised() ? NULL : result;
    }
    /* A range of a list is read by index, which also raises for a range its list outgrew. */
    if (kt_is_sub_list(iterable)) {
        kt_int length = kt_list_size(iterable);
        if (kt_raised()) {
            return NULL;
        }
        KRef elements = kt_array_new(&kt_type_array, length);
        KRef result = kt_list_of(elements);
        for (kt_int at = 0; at < length; at++) {
            KRef element = kt_list_get(iterable, at);
            if (kt_raised()) {
                return NULL;
            }
            kt_elements_of(elements)[at] = element;
        }
        return result;
    }
    /* Storage of this function's own, never a growable list's: how a list stores its elements is
       that list's business. */
    KRef elements = kt_array_new(&kt_type_array, 10);
    kt_int count = 0;
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return NULL;
        }
        if (count == kt_length_of(elements)) {
            if (count == 0x7fffffff) {
                kt_fail_oom();
            }
            elements = kt_references_resized(elements, count,
                                             count > 0x7fffffff / 2 ? 0x7fffffff : count * 2);
        }
        kt_elements_of(elements)[count++] = element;
    }
    if (kt_raised()) {
        return NULL;
    }
    if (count < kt_length_of(elements)) {
        elements = kt_references_resized(elements, count, count);
    }
    return kt_list_of(elements);
}

KRef kt_iterable_reversed(KRef iterable) { return kt_iterable_snapshot(iterable, 1); }

/* `value in xs` and `xs.indexOf(value)` over an ITERABLE. Elements are compared with `equals`, as
   Kotlin's own are — the list form already does, and a range's is the same question asked of the
   numbers it yields. */
kt_int kt_iterable_index_of(KRef iterable, KRef value) {
    KRef iterator = kt_iterable_iterator(iterable);
    uint32_t at = kt_walk_counter_origin;
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised() || kt_counter_overflowed(at, KT_COUNTS_INDICES)) {
            return -1;
        }
        /* The ARGUMENT's `equals`, as Kotlin's `element == item` asks. As in `kt_list_index_of`, an
           `equals` that threw ends the search with no index. */
        kt_boolean equal = kt_equals(value, element);
        if (kt_raised()) {
            return -1;
        }
        if (equal) {
            return (kt_int)at;
        }
        at++;
    }
    return -1;
}

/* Kotlin's `Iterable.contains` asks a `Collection` its own `contains`, which for a set or a map's
   view is a hash lookup rather than this walk. A map is no `Iterable`, so it is not asked. */
kt_boolean kt_iterable_contains(KRef iterable, KRef value) {
    if (!kt_is_map(iterable) && kt_map_collection_size(iterable) >= 0) {
        return kt_set_contains(iterable, value);
    }
    return kt_iterable_index_of(iterable, value) >= 0;
}

/* `xs + x` and `xs + ys`: a NEW read-only list, never a change to the receiver — that is what
   separates `plus` from `plusAssign`, and Kotlin's contract is that a `List` cannot be changed at
   all. Which of the two a call means is the CALLER's answer, read from the physical parameter the
   same way `plusAssign` reads it: after substitution an element of type `List<T>` and a collection
   of them look alike, and only the declaration tells them apart. */
static KRef kt_iterable_walked_into(KRef iterable, KRef growing) {
    KRef iterator = kt_iterable_iterator(iterable);
    while (kt_more(iterator)) {
        KRef element = kt_iterator_next(iterator);
        if (kt_raised()) {
            return growing;
        }
        kt_mutable_list_add(growing, element);
    }
    return growing;
}

KRef kt_iterable_plus_element(KRef iterable, KRef element) {
    KRef growing = kt_iterable_walked_into(iterable, kt_mutable_list_new());
    if (kt_raised()) {
        return NULL;
    }
    kt_mutable_list_add(growing, element);
    return kt_frozen(growing, 0);
}

KRef kt_iterable_plus_all(KRef iterable, KRef tail) {
    KRef growing = kt_iterable_walked_into(iterable, kt_mutable_list_new());
    if (kt_raised()) {
        return NULL;
    }
    growing = kt_iterable_walked_into(tail, growing);
    if (kt_raised()) {
        return NULL;
    }
    return kt_frozen(growing, 0);
}

/* `xs.sumOf { … }`. Kotlin declares one per width the selector may answer, and the answer's TYPE
   is the selector's — so which of these a call reaches is decided where the declaration is in
   sight, and each unboxes what `invoke` hands back at the width its own name says. Summing at one
   width and narrowing afterwards would not do: `Int` addition wraps and `Long` addition does not,
   and a program that sums to an overflow is entitled to Kotlin's answer. */
/* The selector's answer for the next element, or NULL when the walk or the selector raised --
   which `kt_raised` then tells the caller, before it unboxes anything. */
static KRef kt_select_next(KRef iterator, KRef selector) {
    KRef element = kt_iterator_next(iterator);
    if (kt_raised()) {
        return NULL;
    }
    return kt_invoke_one(selector, element);
}

kt_int kt_iterable_sum_of_int(KRef iterable, KRef selector) {
    KRef iterator = kt_iterable_iterator(iterable);
    kt_int total = 0;
    while (kt_more(iterator)) {
        KRef selected = kt_select_next(iterator, selector);
        if (kt_raised()) {
            return 0;
        }
        total = (kt_int)((uint32_t)total + (uint32_t)kt_unbox_int(selected));
    }
    return kt_raised() ? 0 : total;
}

kt_long kt_iterable_sum_of_long(KRef iterable, KRef selector) {
    KRef iterator = kt_iterable_iterator(iterable);
    kt_long total = 0;
    while (kt_more(iterator)) {
        KRef selected = kt_select_next(iterator, selector);
        if (kt_raised()) {
            return 0;
        }
        total = (kt_long)((uint64_t)total + (uint64_t)kt_unbox_long(selected));
    }
    return kt_raised() ? 0 : total;
}

kt_double kt_iterable_sum_of_double(KRef iterable, KRef selector) {
    KRef iterator = kt_iterable_iterator(iterable);
    kt_double total = 0.0;
    while (kt_more(iterator)) {
        KRef selected = kt_select_next(iterator, selector);
        if (kt_raised()) {
            return 0.0;
        }
        total += kt_unbox_double(selected);
    }
    return kt_raised() ? 0 : total;
}

/* `next()` at a site whose element type is `Int`: the number itself. A list's iterator reads it
   from the list's storage without boxing; any other iterator answers what `kt_iterator_next` does,
   unboxed, with an exception it raised the one that propagates. */
kt_int kt_iterator_next_int(KRef iterator) {
    if (iterator != NULL && kt_is_list_iterator(iterator)) {
        KListIterator *self = (KListIterator *)iterator;
        kt_int at = kt_list_iterator_step(self);
        return at < 0 ? 0 : kt_list_get_int(self->list, at);
    }
    KRef element = kt_iterator_next(iterator);
    if (kt_pending_exception() != NULL) {
        return 0;
    }
    return kt_unbox_int(element);
}

/* `next()` at a site whose element type is `Long`: see `kt_iterator_next_int`. */
kt_long kt_iterator_next_long(KRef iterator) {
    if (iterator != NULL && kt_is_list_iterator(iterator)) {
        KListIterator *self = (KListIterator *)iterator;
        kt_int at = kt_list_iterator_step(self);
        return at < 0 ? 0 : kt_list_get_long(self->list, at);
    }
    KRef element = kt_iterator_next(iterator);
    if (kt_pending_exception() != NULL) {
        return 0;
    }
    return kt_unbox_long(element);
}

KRef kt_iterator_next(KRef iterator) {
    if (iterator == NULL) {
        kt_null_receiver();
        return NULL;
    }
    if (kt_is_list_iterator(iterator)) {
        return kt_list_iterator_next(iterator);
    }
    if (kt_walk_is(iterator)) {
        /* Asked before the read, because the array read does not check: an element past the end
           is whatever follows the storage. */
        if (kt_walk_exhausted(iterator)) {
            return NULL;
        }
        KWalk *walk = (KWalk *)iterator;
        if (iterator->header.type == &kt_type_chars_iterator) {
            return kt_box_char(kt_chars_next(walk));
        }
        kt_int at = walk->at;
        walk->at = at + 1;
        return kt_array_element(walk->over, at);
    }
    if (iterator->header.type == &kt_type_indexing_iterator) {
        KIndexingIterator *counting = (KIndexingIterator *)iterator;
        /* Kotlin's `IndexedValue(checkIndexOverflow(index++), iterator.next())`: the index is
           checked and bumped before the element is fetched. The element stays in a local across
           the allocation below so the collector sees it as a root. */
        uint32_t at = counting->at;
        if (kt_counter_overflowed(at, KT_COUNTS_INDICES)) {
            return NULL;
        }
        counting->at = at + 1;
        KRef element = kt_iterator_next(counting->source);
        if (kt_raised()) {
            return NULL;
        }
        return kt_indexed_value((kt_int)at, element);
    }
    if (KT_WALK(iterator->header.type, walk_next) != NULL) {
        return KT_WALK(iterator->header.type, walk_next)(iterator);
    }
    kt_long value = kt_range_iterator_next(iterator);
    /* An exhausted range raised, and its zero is no element to box. */
    if (kt_raised()) {
        return NULL;
    }
    if (iterator->header.type == &kt_type_long_progression_iterator) {
        return kt_box_long(value);
    }
    if (iterator->header.type == &kt_type_char_progression_iterator) {
        return kt_box_char((kt_char)value);
    }
    if (iterator->header.type == &kt_type_uint_progression_iterator) {
        return kt_box_uint((kt_int)value);
    }
    if (iterator->header.type == &kt_type_ulong_progression_iterator) {
        return kt_box_ulong(value);
    }
    return kt_box_int((kt_int)value);
}

/* Kotlin's `List.equals`: elementwise equal, in order, and only against another `List` — which is
   an `is` against the interface, so a list class of the program's own is compared too. A list
   never equals a set with the same members, and a `List` equals a `MutableList` holding the same
   things. Each element answers through its own `equals`, and one that throws ends the comparison
   whatever it returned.

   Two of the runtime's lists compare by index. A program's list is walked through its own
   iterator, the one member of it this side can reach, the way the JVM's `AbstractList.equals`
   walks the other list: `hasNext`, then `next`, then this element's `equals` with it, element by
   element, and at the end the other list must have nothing left. Every call into the program is
   followed by a look for the exception it may have thrown. */
static kt_boolean kt_list_equals(KRef self, KRef other) {
    if (self == other) {
        return true;
    }
    if (!kt_is_instance(other, &kt_type_list_interface)) {
        return false;
    }
    kt_int size = kt_list_size(self);
    if (kt_is_runtime_list(other)) {
        if (size != kt_list_size(other)) {
            return false;
        }
        for (kt_int i = 0; i < size; i++) {
            kt_boolean equal = kt_equals(kt_list_get(self, i), kt_list_get(other, i));
            if (kt_raised() || !equal) {
                return false;
            }
        }
        return true;
    }
    KRef walk = kt_iterable_iterator(other);
    for (kt_int i = 0; i <= size; i++) {
        kt_boolean more = kt_more(walk);
        if (kt_raised()) {
            return false;
        }
        if (i == size || !more) {
            return i == size && !more;
        }
        KRef theirs = kt_iterator_next(walk);
        if (kt_raised()) {
            return false;
        }
        kt_boolean equal = kt_equals(kt_list_get(self, i), theirs);
        if (kt_raised() || !equal) {
            return false;
        }
    }
    return false;
}

/* Kotlin's own: 1 folded with `31 * h + e.hashCode()`, a null element contributing 0. */
static kt_int kt_list_hash_code(KRef self) {
    kt_int length = kt_list_size(self);
    uint32_t hash = 1;
    for (kt_int i = 0; i < length; i++) {
        kt_int element_hash = kt_hash_code(kt_list_get(self, i));
        /* A `hashCode` that threw ends the fold before its answer is folded in; the zero is no
           hash, and the caller finds the exception pending before it reads one. */
        if (kt_raised()) {
            return 0;
        }
        hash = 31u * hash + (uint32_t)element_hash;
    }
    return (kt_int)hash;
}

/* `[a, b, c]`, each element through its own `toString` — which is what makes this a loop over
   `kt_string_plus` rather than a render into one buffer: an element's rendering may itself
   allocate, and the joined text has to stay reachable across that. A list that holds itself
   renders that element as `(this Collection)`, Kotlin's `AbstractCollection.toString`, rather
   than recursing into its own `toString`. */
static KRef kt_list_to_string(KRef self) {
    kt_int length = kt_list_size(self);
    KRef text = kt_string_utf8("[", 1);
    for (kt_int i = 0; i < length; i++) {
        if (i > 0) {
            text = kt_string_plus(text, kt_string_utf8(", ", 2));
        }
        KRef element = kt_list_get(self, i);
        KRef rendered = element == self ? kt_string_utf8("(this Collection)", 17)
                                        : kt_to_string(element);
        /* A `toString` that threw leaves the rendering there: its answer is no text, and the
           elements after it are not asked for theirs. */
        if (kt_raised()) {
            return NULL;
        }
        text = kt_string_plus(text, rendered);
    }
    return kt_string_plus(text, kt_string_utf8("]", 1));
}
