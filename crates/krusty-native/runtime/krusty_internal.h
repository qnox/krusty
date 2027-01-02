/* krusty native runtime: what its translation units share and generated code never sees.

   `krusty_rt.h` is the contract generated code is written against. This header is the runtime's
   own: the layout of a built-in value, and the handful of helpers that `krusty_rt.c` defines and
   `krusty_collections.c` calls, or the other way round. Nothing outside `src/native/runtime/`
   includes it. */
#ifndef KRUSTY_INTERNAL_H
#define KRUSTY_INTERNAL_H

#include "krusty_rt.h"
#include "krusty_sys.h"

#define KT_FAIL(literal) KT_SYS_FAIL(literal)

/* The names of a class of the runtime's own: `simple` in `package` (which ends in its dot), both
   published as a member class's (`KType.class_names`), and the rendered name their join. Written
   as two literals so the simple name is its own text rather than the tail of a split. */
#define KT_NAMED(package, simple)                                                                  \
    .name = package simple, .name_length = sizeof(package simple) - 1,                             \
    .qualified_name = package simple, .qualified_name_length = sizeof(package simple) - 1,         \
    .simple_name = simple, .simple_name_length = sizeof(simple) - 1,                               \
    .class_names = KT_CLASS_NAMES_MEMBER

/* A class Kotlin declares as an anonymous object, such as what `Array.asList` answers: `rendered`
   is what its `toString` and class literal print, and it publishes neither reflection name. */
#define KT_ANONYMOUS(rendered)                                                                     \
    .name = rendered, .name_length = sizeof(rendered) - 1, .class_names = KT_CLASS_NAMES_ANONYMOUS

/* Every built-in value is one of these; the header's type says which. */
struct KObject {
    KObjectHeader header;
    union {
        struct {
            /* The heap byte array holding the text, or NULL when `bytes` points into static
               storage (a literal). This is the string type's one reference field: it is what
               keeps the text alive exactly as long as the string. */
            KRef storage;
            const char *bytes;
            kt_int byte_length;
            /* The text's length in UTF-16 units plus one, once `kt_string_length` has counted it;
               zero until then. A string's text never changes, so it is normally counted at most
               once. INT32_MAX units cannot be encoded with this sentinel and remain uncached. A
               count equal to `byte_length` says every byte is ASCII: `s[i]` is then byte `i`. */
            kt_int units_plus_one;
        } string;
        kt_byte byte_value;
        kt_short short_value;
        kt_int int_value;
        kt_long long_value;
        kt_char char_value;
        kt_boolean boolean_value;
        kt_float float_value;
        kt_double double_value;
    } as;
};

/* A string: the built-in object, followed by where the last `s[i]` on non-ASCII text stopped.

   Kotlin indexes a string by UTF-16 unit and the text is stored as UTF-8, so finding unit `i`
   walks the bytes. A scan `for (i in s.indices) s[i]` would walk from the start each time and be
   quadratic; resuming from the code point the previous access found makes it linear. The cursor
   packs that code point's first unit (low half) and first byte (high half) into one word so it is
   read and written whole: two threads indexing the same string see one or the other position,
   never a mix. Zero is the start of the text. */
typedef struct KString {
    KObject object;
    uint64_t cursor;
    /* The side table of non-ASCII text (see `kt_string_checkpoints`): the string's kept hash, then
       the checkpoints that bound the walk of any lookup. NULL until such a lookup, or the hash of a
       long string, builds it. It is a reference the collector traces, published with release
       ordering when complete. */
    KRef checkpoints;
} KString;

/* The hash kept for non-ASCII text, whose `cursor` is taken: its `hashCode` of `self` into `hash`
   when one is kept. Only strings longer than a short constant keep one, so that hashing any other
   reads a bounded number of bytes and allocates nothing. */
bool kt_string_kept_long_hash(KRef self, uint32_t *hash);
/* Keep `hash` as the `hashCode` of the non-ASCII string `self`, if it is long enough to. */
void kt_string_keep_long_hash(KRef self, uint32_t hash);
/* Update `near_unit` and `near_at` from the checkpoint at or before `index` when `distance`
   exceeds one checkpoint span. */
void kt_string_checkpoint_place(KRef self, const char *bytes, kt_int byte_length, kt_int units,
                                kt_int index, kt_int distance, kt_int *near_unit,
                                kt_int *near_at);

/* A `StringBuilder`: a growable UTF-8 buffer. `units_plus_one` and `cursor` serve it the way the
   same-named facts serve a string (`KObject.as.string.units_plus_one`, `KString.cursor`), but its
   text changes, so they are kept honest by the operations that change it: an append extends the
   unit count and leaves the cursor, which lies in the old prefix, and every other change resets
   both to unknown. */
typedef struct KStringBuilder {
    KObjectHeader header;
    KRef storage;
    kt_int byte_length;
    kt_int units_plus_one;
    uint64_t cursor;
} KStringBuilder;

#if defined(__linux__)
typedef long KThreadId;
#else
typedef uint64_t KThreadId;
#endif

/* The number of small-object size classes of `krusty_gc.c`, which asserts it. */
#define KT_ALLOC_CLASSES 14

/* A thread that runs Kotlin (`krusty_threads.c`). The first two fields are stored by assembly, at
   the offsets that file asserts. */
/* One initializer a thread is inside, kept in a stack slot of the function that runs it: the
   address of the slot or flag its state lives in, and the record of the initializer around it. */
typedef struct KInitRecord KInitRecord;
struct KInitRecord {
    uintptr_t key;
    KInitRecord *outer;
};

struct KThread {
    /* While released: the callee-saved registers as the code that released it left them. */
    uintptr_t registers[KT_SAVED_REGISTERS];
    /* While released: the stack pointer of that code. Its Kotlin frames lie between this and
       `stack_bottom`. */
    uintptr_t saved_sp;
    uintptr_t stack_bottom;
    /* While released: its exception in flight, which `kt_pending` holds while it runs. */
    KRef pending;
    KThreadId tid;
    bool released;
    KThread *next;
    /* A thread the runtime started, until it first runs: what it runs, and its argument, which is
       a root until the thread takes it. */
    void (*start_routine)(KRef);
    KRef start_argument;
    /* Its start order, which names it in an uncaught report. */
    uint32_t number;
    /* A managed or explicitly registered OS-thread lifetime outlives individual callbacks. */
    bool persistent;
    /* Outside every callback: only object slots remain roots, never the old callback stack. */
    bool dormant;
    struct KThreadObjectSlot *object_slots;
    /* Singleton initializers this thread is inside: it does not hand over the lock at a poll. */
    uint32_t initializer_depth;
    /* The innermost initializer the thread is inside; each record links to the one around it. */
    KInitRecord *init_top;
    /* Foreign calls the thread is in that it made inside an initializer, with the lock released. */
    uint32_t init_blocked;
    /* The chunk this thread allocates each size class from once more than one thread exists: no
       other thread takes from it until a collection or this thread's end returns it. */
    struct KChunk *alloc_lease[KT_ALLOC_CLASSES];
    /* Bytes allocated inside an unlocked window, added to the heap's count when the window closes. */
    uint64_t window_bytes;
};

/* The roots a collection finds outside its own stack, which `krusty_threads.c` knows and
   `krusty_gc.c` marks: the bottom of the holder's stack (0 before `kt_runtime_init`), and every
   released thread's recorded registers, exception and stack, handed to the two scanners below. */
/* `kt_check_uncaught` for a thread of another name: report what is in flight, if anything, as
   Kotlin reports an exception nothing caught on `thread`, and end the process with 134. */
void kt_report_uncaught(const char *thread, size_t thread_length);
/* Write the running thread's name (`main`, `Thread-<n>`) into `name`, of at least 20 bytes, and answer its length. */
size_t kt_current_thread_name(char *name);

/* The thread that holds the mutator lock, or NULL while every thread is in foreign code. */
extern KThread *kt_running;
/* Whether a second thread has ever been attached; once set it stays, and allocation goes through
   per-thread chunk leases. */
extern bool kt_multi;

/* Fills the boxed small-value caches; `kt_runtime_init` calls it once, before any thread but the first. */
void kt_box_caches_fill(void);
extern bool kt_parallel;
/* This thread's exception slot in a program that runs its threads in parallel: a field of the block
   `%fs` (`tpidr_el0`, `tp`) points to. Defined by the POSIX layer. */
KRef *kt_thread_pending(void);
/* The exception in flight on the running thread. Without `-Xnative-parallel` it is the one global
   compiled code reads after every call; with it, a field of the thread's own block. Runtime code
   reaches it only through this, so the two cannot disagree. */
static inline KRef *kt_pending_slot(void) { return kt_parallel ? kt_thread_pending() : &kt_pending; }
#define KT_PENDING (*kt_pending_slot())
/* Add bytes a window allocated to the count that decides when the next collection comes. */
void kt_gc_count_allocated(uint64_t bytes);
void kt_world_stop(void);
void kt_world_resume(void);
/* The collector returns every lease, with every thread stopped; a thread's end returns its own. */
void kt_threads_forget_leases(void);
void kt_gc_release_leases(KThread *thread);
void kt_initializer_enter(uintptr_t key, KInitRecord *record);
/* Waits while another thread is inside the initializer `key` names; whether it had to wait. */
int32_t kt_initializer_wait(uintptr_t key);
extern uint32_t kt_blocked_inits;
void kt_initializer_leave(void);

/* `kotlin.native.processUnhandledException`: run the program's hook on `thrown`, and end the process
   on the exception the hook raises. */
void Kotlin_processUnhandledException(KRef thrown);

/* The end of the process for an exception that left a function C called. */
void kt_end_on_uncaught_callback(void);

/* The thread ended: its workers (`krusty_workers.c`) end with it. */
void kt_workers_thread_ended(KThread *thread);

/* A NULL-terminated vector of `NAME=value` strings. Linux leaves its auxiliary vector after
   the final NULL. Other platforms expose only the environment vector. */
char **kt_process_environment(void);

/* Called first on every thread the runtime creates, the program's first among them, and last on
   every one but that, before it ends. Defined weakly to nothing: a static program's POSIX layer
   defines them to give each thread the state a C program expects of its own, such as `errno`. A
   program that links a C library has the library's instead. */
void kt_os_thread_begin(void);

/* Whether a dynamic loader started the program: the C library is loaded and owns the thread
   pointer, `errno`, threads and the end of the process. Set before the first thread begins. */
extern bool kt_loader_started;

/* End the process the way the C library's `exit` does: `atexit` handlers run and, in a dynamic
   image, the C library flushes its streams. */
__attribute__((noreturn)) void kt_exit_process(int status);
void kt_os_thread_end(void);

/* `clone(2)` a thread sharing this process onto the stack ending at `stack_top`, running
   `routine(argument)`, which must not return; the kernel clears `*exited` and wakes it when the
   thread ends. Answers the thread's id or a negated errno. */
long kt_clone(unsigned long flags, void *stack_top, uint32_t *exited, void (*routine)(void *),
              void *argument);

/* The flags a thread of this process is cloned with: the address space, files, filesystem view and
   signal handlers shared, and its id word cleared and woken when it ends. */
#define KT_CLONE_THREAD_FLAGS 0x00250f00ul

uintptr_t kt_threads_running_bottom(void);
void kt_threads_scan_released(void);
void kt_gc_scan_word(uintptr_t word);
void kt_gc_scan_range(uintptr_t low, uintptr_t high);

/* A `ByteArray`, the storage of a string's text, and its body. */
typedef KArray KByteArray;

static inline char *kt_bytes_of(KByteArray *array) { return (char *)(array + 1); }

KByteArray *kt_bytes_new(kt_int length);

/* A string naming `byte_length` bytes at `bytes`, kept alive by `storage` (NULL for static text). */
KRef kt_string_of(KRef storage, const char *bytes, kt_int byte_length);

/* The read-only list's layout, which every list shape begins with, and a reference array's
   elements. */
typedef struct KList {
    KObjectHeader header;
    KRef elements;
} KList;

static inline KRef *kt_elements_of(KRef array) { return (KRef *)((KArray *)array + 1); }

/* An array's element count, from the header every array begins with. */
static inline kt_int kt_length_of(KRef array) { return ((const KArray *)array)->length; }

/* The exact signed array a nominal unsigned array class retains, or NULL for another class. */
const KType *kt_unsigned_array_carrier(const KType *type);

/* `kotlin.Any`'s three members, the table of every runtime type that overrides none of them. */
extern const kt_fn kt_any_vtable[3];

/* A library class the runtime's own classes extend, which a program sees only as a superclass. A
   program that extends the class too has a descriptor of its own for it, so this one is found by
   the name both publish. */
#define KT_ABSTRACT(identifier, package, simple, parent)                                           \
    const KType identifier = {KT_NAMED(package, simple),                                           \
                              .instance_size = sizeof(KObjectHeader),                              \
                              .super = parent,                                                     \
                              .vtable = kt_any_vtable,                                             \
                              .vtable_length = 3,                                                  \
                              .nominal = 1};
extern const KType kt_type_abstract_mutable_collection;

/* A UTF-16 walk over UTF-8 storage, which is what every question Kotlin asks about a string's
   CONTENT needs: the unit is the unit Kotlin counts, and a character above U+FFFF is two of them.
   `pending` holds the trailing surrogate of a pair whose leading half has already been handed out;
   zero is not a valid trailing surrogate, so it doubles as "none". */
typedef struct KUnits {
    const char *bytes;
    kt_int byte_length;
    kt_int at;
    uint32_t pending;
} KUnits;

KUnits kt_units_of(KRef self);
/* The next unit, or zero when the text is exhausted. */
kt_boolean kt_units_next(KUnits *units, kt_char *out);
kt_int kt_string_offset(KRef self, kt_int index, kt_boolean *split);
KUnits kt_units_from(KRef self, kt_int index);
uint32_t kt_code_point_at(const char *bytes, kt_int at, kt_int *width);

/* Whether a value is one of the runtime's ranges or progressions, and whether one is empty in the
   direction it walks. Defined with the ranges in `krusty_rt.c`. */
kt_boolean kt_is_range(KRef value);
kt_boolean kt_range_empty(const KRange *range);

/* The iterator a range or progression hands out, one per element kind, which says how to box what
   it yields. */
extern const KType kt_type_int_progression_iterator;
extern const KType kt_type_long_progression_iterator;
extern const KType kt_type_char_progression_iterator;
extern const KType kt_type_uint_progression_iterator;
extern const KType kt_type_ulong_progression_iterator;
/* `kotlin.collections.CharIterator`, the abstract class a text's iterator subclasses, and its
   `Int` and `Long` twins, which an array's iterator subclasses too. */
extern const KType kt_type_char_iterator;
extern const KType kt_type_int_iterator;
extern const KType kt_type_long_iterator;

/* The walks over arrays and strings, which a range iterator's entry points also answer for:
   whether an iterator is one, and its `hasNext` and `next` as a 64-bit value. Defined in
   `krusty_collections.c`. */
kt_boolean kt_walk_is(KRef iterator);
kt_boolean kt_walk_has_next(KRef iterator);
kt_long kt_walk_next_long(KRef iterator);

/* The value facilities `krusty_classes.c` defines for the rest of the runtime: a built-in value's
   `equals` and `hashCode`, an object's own `toString` through its vtable, and the bits `equals` and
   `hashCode` read from a floating-point value (every NaN collapsed to one). */
kt_boolean kt_builtin_equals(KRef self, KRef other);
kt_int kt_builtin_hash_code(KRef self);
KRef kt_object_to_string(KRef value);
uint64_t kt_double_bits(kt_double value);
uint32_t kt_float_bits(kt_float value);

/* The size of a map, a set or one of a map's views, or -1 for anything else: what a walk sizing
   its result asks. Defined in `krusty_maps.c`. */
kt_int kt_map_collection_size(KRef value);

/* A built-in value of `type`, fields zeroed: the one allocation every box makes. Defined in
   `krusty_rt.c`. */
KRef kt_new(const KType *type);

/* The text `value` renders as, for `print`, string templates and the uncaught report: its bytes,
   their count through `byte_length`, and through `storage` what keeps them alive. An object of the
   program renders through its own `toString`, which may raise; the caller asks the pending slot
   before it reads the answer. Defined in `krusty_rt.c`. */
const char *kt_render(KRef value, kt_int *byte_length, KRef *storage);

/* An unsigned 64-bit value in decimal, into `buffer` (at least 20 bytes); answers the length
   written. Defined in `krusty_lang.c`. */
kt_int kt_render_ulong(uint64_t value, char *buffer);

/* `<a><first><b><second>`, then `<c><third>` when `c` is not NULL, the numbers rendered in decimal:
   the message of a bounds failure. Defined in `krusty_rt.c`. */
KRef kt_bounds_text(const char *a, kt_int first, const char *b, kt_int second, const char *c,
                    kt_int third);

/* Unicode tables behind the regex engine's canonical decomposition (`krusty_regex_decomposition.c`),
   generated into `krusty_regex_decomposition_data.c`. Both arrays are sorted by code point. */
typedef struct KtCombiningClassRange {
    kt_int first;
    kt_int last;
    kt_int combining_class;
} KtCombiningClassRange;
typedef struct KtDecompositionEntry {
    kt_int code_point;
    kt_int pool_offset;
    kt_int length;
} KtDecompositionEntry;
extern const KtCombiningClassRange kt_combining_class_ranges[];
extern const kt_int kt_combining_class_range_count;
extern const KtDecompositionEntry kt_decomposition_entries[];
extern const kt_int kt_decomposition_entry_count;
extern const kt_int kt_decomposition_pool[];

#endif /* KRUSTY_INTERNAL_H */
