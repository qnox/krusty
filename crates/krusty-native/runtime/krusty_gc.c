/* krusty native runtime: the garbage collector. Hand-written freestanding C; build.rs compiles it
   into the runtime for every target. */
#include "krusty_internal.h"

/* ---- heap geometry --------------------------------------------------------------------------- */

#define KT_PAGE_BYTES 4096u
/* A chunk of small objects; an object above the largest size class gets a chunk of its own. */
#define KT_CHUNK_BYTES (64u * 1024u)
/* The least allocation volume between collections; see kt_gc_collect for how it grows. */
#define KT_MIN_COLLECT_BYTES (4u * 1024u * 1024u)

static const uint32_t kt_size_classes[] = {16,  32,  48,  64,   96,   128,  192,
                                           256, 384, 512, 768, 1024, 1536, 2048};
#define KT_CLASS_COUNT ((uint32_t)(sizeof kt_size_classes / sizeof kt_size_classes[0]))
_Static_assert(sizeof kt_size_classes / sizeof kt_size_classes[0] == KT_ALLOC_CLASSES,
               "the thread record holds one lease per size class");

typedef struct KChunk {
    struct KChunk *next_in_class;
    struct KChunk *next_in_heap;
    uint8_t *objects;
    uint64_t *allocated;
    uint64_t *marked;
    size_t mapped_bytes;
    uint32_t object_size;
    /* `2^32 / (object_size / 16)`, rounded up: which slot an offset falls in, by a multiply
       rather than a division. See kt_slot_of. Wider than 32 bits, because one-granule slots
       need `2^32` itself. */
    uint64_t slot_magic;
    uint32_t object_count;
    /* The first word of `allocated` that may still hold a free slot. Only a sweep frees a slot, so
       every word before this one is full until the next sweep resets it to zero. */
    uint32_t scan_word;
    /* The slots of `allocated[scan_word]` that were free when the word was reached and are still
       unclaimed. Allocation takes the lowest, so it needs no search of its own. */
    uint64_t free_mask;
    uint32_t bitmap_words;
    /* A chunk holding one large object. Unmapped, not kept, once that object dies. */
    bool large;
    /* The thread allocating from it, in a program with several threads. */
    KThread *lessee;
} KChunk;

static KChunk *kt_class_chunks[KT_CLASS_COUNT];
/* Where each class's next allocation starts looking. Only a sweep frees an object, so every chunk
   an allocation has passed over since the last sweep is still full: starting there instead of at
   the head keeps an allocation from re-walking them all. A sweep resets every cursor to its head. */
static KChunk *kt_class_cursor[KT_CLASS_COUNT];
static KChunk *kt_all_chunks;

/* The chunk owning each page of the heap, so a candidate root resolves with two loads instead of a
   search. Every chunk is its own mapping, so a page belongs to at most one chunk, and a large chunk
   fills one entry per page. The table is two levels over the page number of a 48-bit address and
   lives in raw mapped memory, which is zero-filled and only touched where the heap is. */
#define KT_PAGE_SHIFT 12u
#define KT_TABLE_BITS 18u
#define KT_TABLE_ENTRIES ((size_t)1 << KT_TABLE_BITS)
#define KT_ADDRESS_BITS 48u

static KChunk ***kt_page_table;

static size_t kt_heap_bytes;
static size_t kt_allocated_since_collect;
static size_t kt_next_collect_at = KT_MIN_COLLECT_BYTES;

/* MEASUREMENT ONLY: KRUSTY_GC_MODE=off never collects, =frequent collects every 64 KiB. */
static int kt_measure_gc_mode(void) {
    static int mode = -1;
    if (mode < 0) {
        mode = 0;
        for (char **e = kt_process_environment(); e != NULL && *e != NULL; e++) {
            const char *k = "KRUSTY_GC_MODE=";
            const char *v = *e;
            while (*k != 0 && *v == *k) { k++; v++; }
            if (*k == 0) { mode = v[0] == 'o' ? 1 : v[0] == 'f' ? 2 : 0; }
        }
    }
    return mode;
}

/* ---- chunk registry -------------------------------------------------------------------------- */

static KChunk **kt_page_slot(uintptr_t address, bool create) {
    uintptr_t page = address >> KT_PAGE_SHIFT;
    size_t high = (size_t)(page >> KT_TABLE_BITS);
    size_t low = (size_t)(page & (KT_TABLE_ENTRIES - 1));
    if (kt_page_table == NULL) {
        if (!create) {
            return NULL;
        }
        kt_page_table = (KChunk ***)kt_map(KT_TABLE_ENTRIES * sizeof(KChunk **));
    }
    KChunk **leaf = kt_page_table[high];
    if (leaf == NULL) {
        if (!create) {
            return NULL;
        }
        leaf = (KChunk **)kt_map(KT_TABLE_ENTRIES * sizeof(KChunk *));
        kt_page_table[high] = leaf;
    }
    return &leaf[low];
}

static void kt_set_chunk_pages(KChunk *chunk, KChunk *owner) {
    uintptr_t start = (uintptr_t)chunk;
    for (uintptr_t at = start; at < start + chunk->mapped_bytes; at += KT_PAGE_BYTES) {
        *kt_page_slot(at, true) = owner;
    }
}

static void kt_register_chunk(KChunk *chunk) { kt_set_chunk_pages(chunk, chunk); }

static void kt_unregister_chunk(KChunk *chunk) { kt_set_chunk_pages(chunk, NULL); }

/* The chunk whose object area contains `address`, or NULL. Anything outside the heap — static
   storage, the stack, an integer that looks like nothing — resolves to NULL here, which is the one
   place that decides an address is not an object. A chunk's header and bitmaps share its first
   pages with the objects, so the page says which chunk to ask and the object area decides. */
static KChunk *kt_chunk_of(uintptr_t address) {
    if ((address >> KT_ADDRESS_BITS) != 0) {
        return NULL;
    }
    KChunk **slot = kt_page_slot(address, false);
    if (slot == NULL) {
        return NULL;
    }
    KChunk *chunk = *slot;
    if (chunk == NULL) {
        return NULL;
    }
    uintptr_t start = (uintptr_t)chunk->objects;
    uintptr_t end = start + (uintptr_t)chunk->object_size * chunk->object_count;
    return address >= start && address < end ? chunk : NULL;
}

/* The smallest size class holding a request of `granules` 16-byte granules, for the 1 to 128 the
   classes cover. In granules the classes are 1, 2, 3, 4 and then two per power of two: 6 and 8, 12
   and 16, up to 96 and 128. */
static const uint8_t kt_class_by_granules[129] = {
    [0] = 0,        [1] = 0,        [2] = 1,        [3] = 2,        [4] = 3,
    [5 ... 6] = 4,  [7 ... 8] = 5,  [9 ... 12] = 6, [13 ... 16] = 7, [17 ... 24] = 8,
    [25 ... 32] = 9, [33 ... 48] = 10, [49 ... 64] = 11, [65 ... 96] = 12, [97 ... 128] = 13,
};

/* The smallest size class holding `size` bytes, or KT_CLASS_COUNT for a large object. */
static uint32_t kt_class_for(uint32_t size) {
    /* Checked before rounding, which would wrap a size near the 32-bit limit to a small class. */
    if (size > kt_size_classes[KT_CLASS_COUNT - 1]) {
        return KT_CLASS_COUNT;
    }
    return kt_class_by_granules[(size + 15u) >> 4];
}

/* The slot of `chunk` that `offset` bytes into its object area falls in.

   A small chunk's slots are `k` granules of 16 bytes, at most 128, and a chunk holds at most 4096
   granules, so multiplying the granule by the rounded-up `2^32 / k` and keeping the top half is the
   exact quotient: the rounding error stays below `4096 / 2^32` of a slot, short of the `1 / k` gap
   between a granule and the next slot boundary. A large chunk has one slot. */
static uint32_t kt_slot_of(const KChunk *chunk, uintptr_t offset) {
    if (chunk->large) {
        return 0;
    }
    return (uint32_t)(((uint64_t)(offset >> 4) * chunk->slot_magic) >> 32);
}

static KChunk *kt_new_chunk(uint32_t object_size, uint32_t object_count, bool large) {
    size_t bitmap_words = ((size_t)object_count + 63u) / 64u;
    size_t header = sizeof(KChunk) + 2 * bitmap_words * sizeof(uint64_t);
    header = (header + 15u) & ~(size_t)15u;
    size_t total = header + (size_t)object_size * object_count;
    total = (total + KT_PAGE_BYTES - 1) & ~(size_t)(KT_PAGE_BYTES - 1);

    /* kt_map returns zero-filled pages, so the bitmaps start clear and the header fields start
       at zero without a pass over them. */
    KChunk *chunk = (KChunk *)kt_map(total);
    chunk->allocated = (uint64_t *)((uint8_t *)chunk + sizeof(KChunk));
    chunk->marked = chunk->allocated + bitmap_words;
    chunk->objects = (uint8_t *)chunk + header;
    chunk->object_size = object_size;
    if (!large) {
        uint64_t granules = object_size / 16u;
        chunk->slot_magic = (((uint64_t)1 << 32) + granules - 1u) / granules;
    }
    /* Page rounding may leave room past `object_count` objects; the bitmaps were sized for
       exactly that many, so the slack stays unused rather than unaccounted for. */
    chunk->object_count = object_count;
    chunk->bitmap_words = (uint32_t)bitmap_words;
    chunk->free_mask = ~(uint64_t)0;
    chunk->mapped_bytes = total;
    chunk->large = large;
    chunk->next_in_heap = kt_all_chunks;
    kt_all_chunks = chunk;
    kt_heap_bytes += total;
    kt_register_chunk(chunk);
    return chunk;
}

/* How many slots of `chunk` hold an allocated object: the set bits of its allocation bitmap. Counted
   when asked rather than on every allocation, because only a collection and the statistics ask. */
static uint32_t kt_chunk_live(const KChunk *chunk) {
    uint32_t live = 0;
    for (uint32_t word = 0; word < chunk->bitmap_words; word++) {
        live += (uint32_t)__builtin_popcountll(chunk->allocated[word]);
    }
    return live;
}

static bool kt_bit(const uint64_t *bits, uint32_t index) {
    return (bits[index / 64u] >> (index % 64u)) & 1u;
}

static void kt_set_bit(uint64_t *bits, uint32_t index) {
    bits[index / 64u] |= (uint64_t)1 << (index % 64u);
}

/* ---- marking --------------------------------------------------------------------------------- */

/* An explicit mark stack: the depth of a Kotlin object graph is program data, and recursing on it
   would turn a deep list into a stack overflow inside the collector. */
static void **kt_mark_stack;
static size_t kt_mark_top;
static size_t kt_mark_capacity;

static void kt_mark_push(void *object) {
    if (kt_mark_top == kt_mark_capacity) {
        size_t capacity = kt_mark_capacity == 0 ? 1024 : kt_mark_capacity * 2;
        void **grown = (void **)kt_map(capacity * sizeof(void *));
        for (size_t i = 0; i < kt_mark_top; i++) {
            grown[i] = kt_mark_stack[i];
        }
        if (kt_mark_stack != NULL) {
            kt_unmap(kt_mark_stack, kt_mark_capacity * sizeof(void *));
        }
        kt_mark_stack = grown;
        kt_mark_capacity = capacity;
    }
    kt_mark_stack[kt_mark_top++] = object;
}

/* Mark whatever `address` points at, if it points into an allocated object. Interior pointers
   count: a C compiler may keep a pointer to a field rather than to the object. A freed slot is
   never marked, so a stale pointer to one cannot resurrect it — its first word is a free-list
   link, not a type. */
static void kt_mark_candidate(uintptr_t address) {
    KChunk *chunk = kt_chunk_of(address);
    if (chunk == NULL) {
        return;
    }
    uint32_t index = kt_slot_of(chunk, address - (uintptr_t)chunk->objects);
    if (!kt_bit(chunk->allocated, index) || kt_bit(chunk->marked, index)) {
        return;
    }
    kt_set_bit(chunk->marked, index);
    kt_mark_push(chunk->objects + (size_t)index * chunk->object_size);
}

/* The pointer-sized word stored at `at`, read as bytes.

   The collector reads memory whose declared type it does not know: a stack slot that holds an
   `int` or a spilled register, an object's field whose type is `KRef` (a pointer to a struct the
   collector never names), a program's global slot declared as some `KRef`. Reading any of those
   through a `uintptr_t *` or `void **` lvalue is undefined under C's effective-type rules, and at
   -O2 a compiler may assume such a read cannot see a store made through the real type — so a live
   reference could be missed. A fixed-size `__builtin_memcpy` reads the bytes whatever their type,
   and compiles to the same single load. */
static uintptr_t kt_load_word(const void *at) {
    uintptr_t word;
    __builtin_memcpy(&word, at, sizeof word);
    return word;
}

/* ---- weak references -------------------------------------------------------------------------

   `kotlin.native.ref.WeakReference` asks the runtime for a `WeakReferenceImpl` through
   `Konan_getWeakReferenceImpl`. The runtime builds the library's own object through the
   `makePermanentWeakReferenceImpl` export, which holds its referent in one field, and keeps the
   pair here, in memory the collector does not scan. The collector never follows that field
   (`kt_trace`), and after marking it empties the field of every object whose referent was not
   reached, so `get()` answers `null` from then on. A referent outside the collected heap lives
   for the whole run, so its reference is never emptied. */

typedef struct {
    KRef impl;
    KRef referent;
} KWeakEntry;

static KWeakEntry *kt_weak_entries;
static size_t kt_weak_count;
static size_t kt_weak_capacity;
/* The type of the library's weak reference object, known once the first one is made. */
static const KType *kt_weak_reference_type;

/* Drain the mark stack, tracing each object's reference fields PRECISELY from its type. */
/* Objects taken off the mark stack wait here, prefetched, before they are read: the header of an
   object nothing has touched since the last collection is a cache miss, and the next objects'
   misses are served while this one is traced. Marking is most of a collection, and most of it is
   waiting for memory. */
#define KT_PREFETCH_SLOTS 8u

static void kt_trace(void) {
    uint8_t *queue[KT_PREFETCH_SLOTS];
    uint32_t head = 0;
    uint32_t queued = 0;
    for (;;) {
        while (queued < KT_PREFETCH_SLOTS && kt_mark_top > 0) {
            uint8_t *next = (uint8_t *)kt_mark_stack[--kt_mark_top];
            __builtin_prefetch(next);
            queue[(head + queued) % KT_PREFETCH_SLOTS] = next;
            queued++;
        }
        if (queued == 0) {
            break;
        }
        uint8_t *object = queue[head];
        /* A volatile store, so the slot is really cleared: the array dies with this call, and a stale
           pointer left in that stack memory would be read by the next collection's conservative scan
           as a root. */
        ((uint8_t *volatile *)queue)[head] = NULL;
        head = (head + 1) % KT_PREFETCH_SLOTS;
        queued--;
        const KType *type = ((KObjectHeader *)object)->type;
        if (type == NULL) {
            continue;
        }
        /* A weak reference's object holds the referent in a field the collector must not follow:
           the referent stays alive only through other paths, and `kt_weak_clear_dead` empties the
           field when none was found. */
        if (type == kt_weak_reference_type) {
            continue;
        }
        for (uint32_t i = 0; i < type->reference_count; i++) {
            uintptr_t field = kt_load_word(object + type->reference_offsets[i]);
            if (field != 0) {
                kt_mark_candidate(field);
            }
        }
        /* An array of references: its elements are as precisely traced as a field is. The count is
           the array's own, so a `LongArray` of the same width is never walked as pointers. */
        if (type->element_references) {
            const KArray *array = (const KArray *)object;
            for (kt_int i = 0; i < array->length; i++) {
                uintptr_t element =
                    kt_load_word(object + type->instance_size + (uint32_t)i * type->element_size);
                if (element != 0) {
                    kt_mark_candidate(element);
                }
            }
        }
    }
}

/* A word found by scanning the stack or the registers, rather than read from a slot the program
   declared, may be a pointer one past the end of an ARRAY: a C compiler walking an array's
   elements may keep only the loop's end pointer once the base is dead. When the array fills its
   slot exactly, that address is the next slot's start, or lies past the chunk altogether, so on its
   own it would reach the wrong object or none.

   So a scanned word also counts for the array whose elements end exactly there. Only an array: its
   elements are what a loop walks, and no C code forms the end of a plain object. Only its exact
   end, read from the array's own length. A pointer to an object's start therefore keeps nothing
   else alive — the object allocated just before it is retained only if it is an array ending at
   that very address. A field of a heap object is traced precisely and always holds an object's
   start, so only the scanned roots are asked this. */
static void kt_mark_array_ending_at(uintptr_t end) {
    uintptr_t last = end - 1;
    KChunk *chunk = kt_chunk_of(last);
    if (chunk == NULL) {
        return;
    }
    uint32_t index = kt_slot_of(chunk, last - (uintptr_t)chunk->objects);
    if (!kt_bit(chunk->allocated, index)) {
        return;
    }
    const uint8_t *object = chunk->objects + (size_t)index * chunk->object_size;
    const KType *type = ((const KObjectHeader *)object)->type;
    if (type == NULL || type->element_size == 0) {
        return;
    }
    const KArray *array = (const KArray *)object;
    uintptr_t elements_end = (uintptr_t)object + type->instance_size +
                             (uintptr_t)(uint32_t)array->length * type->element_size;
    if (elements_end == end) {
        kt_mark_candidate(last);
    }
}

static void kt_mark_scanned(uintptr_t address) {
    kt_mark_candidate(address);
    if (address != 0) {
        kt_mark_array_ending_at(address);
    }
}

/* ---- roots ----------------------------------------------------------------------------------- */

/* Global reference slots the emitted program declares (top-level properties). Registered rather
   than discovered, because a freestanding program has no portable way to find its own data
   section, and guessing at one would either miss roots or scan unrelated memory. The program
   registers one per enum entry, top-level property and `object`, and the runtime one for all the
   string literals together, so the count is the size of the program's declarations; the registry
   grows in raw mapped memory like the chunk registry does. */
static void ***kt_globals;
static size_t kt_global_count;
static size_t kt_global_capacity;

void kt_gc_add_global_root(void **slot) {
    if (kt_global_count == kt_global_capacity) {
        size_t capacity = kt_global_capacity == 0 ? 256 : kt_global_capacity * 2;
        void ***grown = (void ***)kt_map(capacity * sizeof(void **));
        for (size_t i = 0; i < kt_global_count; i++) {
            grown[i] = kt_globals[i];
        }
        if (kt_globals != NULL) {
            kt_unmap(kt_globals, kt_global_capacity * sizeof(void **));
        }
        kt_globals = grown;
        kt_global_capacity = capacity;
    }
    kt_globals[kt_global_count++] = slot;
}

/* Scan a stack range word by word. A reference is stored aligned, so stepping by pointer size is
   sufficient. */
void kt_gc_scan_range(uintptr_t low, uintptr_t high) {
    low = (low + sizeof(void *) - 1) & ~(uintptr_t)(sizeof(void *) - 1);
    for (uintptr_t at = low; at + sizeof(void *) <= high; at += sizeof(void *)) {
        kt_mark_scanned(kt_load_word((const void *)at));
    }
}

void kt_gc_scan_word(uintptr_t word) { kt_mark_scanned(word); }

/* Spill the callee-saved registers to the stack so the scan below sees them. A reference whose
   only copy is in a register is invisible to a stack scan, and would be collected while live.
   Not inlined: the scan starts at this frame's `saved`, which must be the deepest frame with
   anything to find. */
__attribute__((noinline)) static void kt_scan_registers_and_stack(uintptr_t stack_bottom) {
    uintptr_t saved[16];
    for (unsigned i = 0; i < 16; i++) {
        saved[i] = 0;
    }
#if defined(__x86_64__)
    __asm__ volatile("movq %%rbx, %0\n\tmovq %%rbp, %1\n\tmovq %%r12, %2\n\tmovq %%r13, %3\n\t"
                     "movq %%r14, %4\n\tmovq %%r15, %5"
                     : "=m"(saved[0]), "=m"(saved[1]), "=m"(saved[2]), "=m"(saved[3]),
                       "=m"(saved[4]), "=m"(saved[5])
                     :
                     : "memory");
#if defined(_WIN32)
    /* Win64 also preserves these general-purpose registers across calls. */
    __asm__ volatile("movq %%rdi, %0\n\tmovq %%rsi, %1"
                     : "=m"(saved[6]), "=m"(saved[7])
                     :
                     : "memory");
#endif
#elif defined(__aarch64__)
    __asm__ volatile("str x19, %0\n\tstr x20, %1\n\tstr x21, %2\n\tstr x22, %3\n\tstr x23, %4\n\t"
                     "str x24, %5\n\tstr x25, %6\n\tstr x26, %7\n\tstr x27, %8\n\tstr x28, %9"
                     : "=m"(saved[0]), "=m"(saved[1]), "=m"(saved[2]), "=m"(saved[3]),
                       "=m"(saved[4]), "=m"(saved[5]), "=m"(saved[6]), "=m"(saved[7]),
                       "=m"(saved[8]), "=m"(saved[9])
                     :
                     : "memory");
#elif defined(__riscv) && __riscv_xlen == 64
    __asm__ volatile("sd s0, %0\n\tsd s1, %1\n\tsd s2, %2\n\tsd s3, %3\n\tsd s4, %4\n\t"
                     "sd s5, %5\n\tsd s6, %6\n\tsd s7, %7\n\tsd s8, %8\n\tsd s9, %9\n\t"
                     "sd s10, %10\n\tsd s11, %11"
                     : "=m"(saved[0]), "=m"(saved[1]), "=m"(saved[2]), "=m"(saved[3]),
                       "=m"(saved[4]), "=m"(saved[5]), "=m"(saved[6]), "=m"(saved[7]),
                       "=m"(saved[8]), "=m"(saved[9]), "=m"(saved[10]), "=m"(saved[11])
                     :
                     : "memory");
#else
#error "krusty native: unsupported architecture"
#endif
    for (unsigned i = 0; i < 16; i++) {
        kt_mark_scanned(saved[i]);
    }

    /* Every frame between this one and the thread's entry into Kotlin lies above `saved`. */
    kt_gc_scan_range((uintptr_t)&saved[0], stack_bottom);
}

static bool kt_is_marked(KRef reference) {
    KChunk *chunk = kt_chunk_of((uintptr_t)reference);
    if (chunk == NULL) {
        return true;
    }
    uint32_t index = kt_slot_of(chunk, (uintptr_t)reference - (uintptr_t)chunk->objects);
    return kt_bit(chunk->marked, index);
}

/* After marking: forget the weak references that died, and empty the field of each live one whose
   referent was not reached. */
static void kt_weak_clear_dead(void) {
    size_t kept = 0;
    for (size_t i = 0; i < kt_weak_count; i++) {
        KWeakEntry entry = kt_weak_entries[i];
        if (!kt_is_marked(entry.impl)) {
            continue;
        }
        if (kt_is_marked(entry.referent)) {
            kt_weak_entries[kept++] = entry;
            continue;
        }
        const KType *type = ((KObjectHeader *)entry.impl)->type;
        for (uint32_t field = 0; field < type->reference_count; field++) {
            uintptr_t empty = 0;
            __builtin_memcpy((uint8_t *)entry.impl + type->reference_offsets[field], &empty,
                             sizeof empty);
        }
    }
    kt_weak_count = kept;
}

static void kt_weak_register(KRef impl, KRef referent) {
    if (kt_chunk_of((uintptr_t)referent) == NULL) {
        return;
    }
    if (kt_weak_count == kt_weak_capacity) {
        size_t capacity = kt_weak_capacity == 0 ? 256 : kt_weak_capacity * 2;
        KWeakEntry *grown = (KWeakEntry *)kt_map(capacity * sizeof(KWeakEntry));
        for (size_t i = 0; i < kt_weak_count; i++) {
            grown[i] = kt_weak_entries[i];
        }
        if (kt_weak_entries != NULL) {
            kt_unmap(kt_weak_entries, kt_weak_capacity * sizeof(KWeakEntry));
        }
        kt_weak_entries = grown;
        kt_weak_capacity = capacity;
    }
    kt_weak_entries[kt_weak_count].impl = impl;
    kt_weak_entries[kt_weak_count].referent = referent;
    kt_weak_count++;
}

/* ---- collection ------------------------------------------------------------------------------ */

/* Returns the bytes held by surviving objects. Dead small objects go on their chunk's reuse list;
   a dead large object's chunk is returned to the kernel. */
static size_t kt_sweep(size_t *survivors_out) {
    size_t live_bytes = 0;
    size_t survivors_total = 0;
    KChunk **link = &kt_all_chunks;
    while (*link != NULL) {
        KChunk *chunk = *link;
        uint32_t survived = 0;
        /* A word of the bitmaps at a time: what was allocated and marked survives, what was
           allocated and not marked dies by its bit going clear, and every mark is cleared for the
           next collection. A dead object is not touched: allocation finds its slot by the clear
           bit. */
        uint32_t words = chunk->bitmap_words;
        for (uint32_t word = 0; word < words; word++) {
            uint64_t survivors = chunk->allocated[word] & chunk->marked[word];
            chunk->allocated[word] = survivors;
            chunk->marked[word] = 0;
            survived += (uint32_t)__builtin_popcountll(survivors);
        }
        chunk->scan_word = 0;
        chunk->free_mask = ~chunk->allocated[0];
        live_bytes += (size_t)survived * chunk->object_size;
        survivors_total += survived;
        if (chunk->large && survived == 0) {
            *link = chunk->next_in_heap;
            kt_unregister_chunk(chunk);
            kt_heap_bytes -= chunk->mapped_bytes;
            kt_unmap(chunk, chunk->mapped_bytes);
            continue;
        }
        link = &chunk->next_in_heap;
    }
    *survivors_out = survivors_total;
    return live_bytes;
}

static bool kt_collecting;

/* What the last collection measured, which `GC.lastGCInfo` reports. A collection here is one
   stop-the-world pass on the calling thread, so its pauses span the whole of it. */
struct KCollectionStats {
    int64_t epoch;
    int64_t start_ns;
    int64_t end_ns;
    int64_t marked;
    int64_t swept;
    int64_t bytes_before;
    int64_t bytes_after;
    int64_t globals;
};
static struct KCollectionStats kt_last_collection;

#if defined(__linux__)
int clock_gettime(int clock, void *time);

static int64_t kt_monotonic_ns(void) {
    long now[2];
    clock_gettime(1 /* CLOCK_MONOTONIC */, now);
    return (int64_t)now[0] * 1000000000 + (int64_t)now[1];
}
#else
static int64_t kt_monotonic_ns(void) { return kt_os_monotonic_ns(); }
#endif

void kt_gc_collect(void) {
    /* Without the stack bottom there are no roots, and "no roots" would free everything the
       program holds. That is a bug in whoever produced the entry point, and it must not look
       like a subtle memory corruption. */
    uintptr_t stack_bottom = kt_threads_running_bottom();
    if (stack_bottom == 0) {
        KT_SYS_FAIL("krusty: collection before kt_runtime_init recorded the stack\n");
    }
    /* Nothing a collection calls allocates from the collected heap, so a collection never starts
       during one. If one ever did, from a signal handler or through a later change to marking,
       returning at once would let the allocation that asked for it go ahead on a heap that was
       never swept, beside a collection whose marks are half set. That is a bug in the caller, and
       it must fail where it happens rather than surface later as a corrupted heap. */
    if (kt_collecting) {
        KT_SYS_FAIL("krusty: a collection started during a collection\n");
    }
    kt_collecting = true;
    int64_t started = kt_monotonic_ns();
    size_t objects_before = 0;
    size_t bytes_before_total = 0;
    for (KChunk *chunk = kt_all_chunks; chunk != NULL; chunk = chunk->next_in_heap) {
        uint32_t live = kt_chunk_live(chunk);
        objects_before += live;
        bytes_before_total += (size_t)live * chunk->object_size;
    }
    int64_t bytes_before = (int64_t)bytes_before_total;
    for (size_t i = 0; i < kt_global_count; i++) {
        uintptr_t value = kt_load_word(kt_globals[i]);
        if (value != 0) {
            kt_mark_candidate(value);
        }
    }
    kt_scan_registers_and_stack(stack_bottom);
    /* The running thread's exception in flight: in a parallel program it is in its thread block, which
       no root covers, and the other threads' were saved into their records when they released. */
    if (KT_PENDING != NULL) {
        kt_mark_candidate((uintptr_t)KT_PENDING);
    }
    /* Every other attached thread is released, since this one holds the lock: its frames, its
       registers as it left them, and its exception in flight. */
    kt_threads_scan_released();
    kt_trace();
    kt_weak_clear_dead();
    size_t objects_after;
    size_t live_bytes = kt_sweep(&objects_after);
    kt_last_collection.epoch++;
    kt_last_collection.start_ns = started;
    kt_last_collection.end_ns = kt_monotonic_ns();
    kt_last_collection.marked = (int64_t)objects_after;
    kt_last_collection.swept = (int64_t)(objects_before - objects_after);
    kt_last_collection.bytes_before = bytes_before;
    kt_last_collection.bytes_after = (int64_t)live_bytes;
    kt_last_collection.globals = (int64_t)kt_global_count;
    for (uint32_t i = 0; i < KT_CLASS_COUNT; i++) {
        kt_class_cursor[i] = kt_class_chunks[i];
    }
    for (KChunk *chunk = kt_all_chunks; chunk != NULL; chunk = chunk->next_in_heap) {
        chunk->lessee = NULL;
    }
    kt_threads_forget_leases();
    /* The next collection comes after as many bytes again as survived this one (at least the
       minimum), so the heap settles at about twice the live set rather than collecting on every
       few allocations when the live set is large. */
    kt_allocated_since_collect = 0;
    kt_next_collect_at = live_bytes > KT_MIN_COLLECT_BYTES ? live_bytes : KT_MIN_COLLECT_BYTES;
    if (kt_measure_gc_mode() == 1) { kt_next_collect_at = (size_t)-1; }
    if (kt_measure_gc_mode() == 2) { kt_next_collect_at = 65536; }
    kt_collecting = false;
}

/* ---- allocation ------------------------------------------------------------------------------ */

static void *kt_take_from(KChunk *chunk) {
    for (;;) {
        if (chunk->free_mask != 0) {
            uint64_t slot = chunk->free_mask & -chunk->free_mask;
            uint32_t index = chunk->scan_word * 64u + (uint32_t)__builtin_ctzll(chunk->free_mask);
            chunk->free_mask &= chunk->free_mask - 1u;
            if (index >= chunk->object_count) {
                /* The padding bits of the last word are never slots. */
                chunk->free_mask = 0;
                chunk->scan_word = chunk->bitmap_words;
                return NULL;
            }
            chunk->allocated[chunk->scan_word] |= slot;
            return chunk->objects + (size_t)index * chunk->object_size;
        }
        if (chunk->scan_word + 1u >= chunk->bitmap_words) {
            chunk->scan_word = chunk->bitmap_words;
            return NULL;
        }
        chunk->scan_word++;
        chunk->free_mask = ~chunk->allocated[chunk->scan_word];
    }
}

/* A taken slot, cleared and stamped with its type. Every slot size is a multiple of 16, so
   clearing by words covers it exactly. */
static void *kt_initialize(uint8_t *object, uint32_t object_size, const KType *type) {
    kt_allocated_since_collect += object_size;
    typedef long long KZeroGranule __attribute__((vector_size(16), aligned(16), may_alias));
    KZeroGranule *granules = (KZeroGranule *)object;
    /* Objects are mostly two to four granules, so a plain loop beats an unrolled one with a remainder. */
#pragma clang loop unroll(disable) vectorize(disable) interleave(disable)
    for (uint32_t i = 0; i < object_size / 16u; i++) {
        granules[i] = (KZeroGranule){0, 0};
    }
    ((KObjectHeader *)object)->type = type;
    return object;
}

/* `chunk` becomes the one `thread` allocates `class_index` from, and the one it had is let go. */
static void kt_lease(KThread *thread, uint32_t class_index, KChunk *chunk) {
    KChunk *held = thread->alloc_lease[class_index];
    if (held != NULL && held != chunk) {
        held->lessee = NULL;
    }
    chunk->lessee = thread;
    thread->alloc_lease[class_index] = chunk;
}

void kt_gc_release_leases(KThread *thread) {
    for (uint32_t i = 0; i < KT_ALLOC_CLASSES; i++) {
        if (thread->alloc_lease[i] != NULL) {
            thread->alloc_lease[i]->lessee = NULL;
            thread->alloc_lease[i] = NULL;
            /* The chunk may have room, and the cursor may have passed it while it was leased. */
            kt_class_cursor[i] = kt_class_chunks[i];
        }
    }
}

/* Every allocation the fast path in kt_gc_allocate does not take: a collection is due, the
   class's current chunk is full, or the object is large. Kept out of line so the common case
   saves and restores no registers. */
__attribute__((noinline)) static void *kt_gc_allocate_slow(const KType *type, uint32_t size) {
    /* Room for the header, which also covers the reuse-list link a swept object holds. */
    if (size < sizeof(KObjectHeader)) {
        size = sizeof(KObjectHeader);
    }

    if (kt_measure_gc_mode() == 1) { kt_next_collect_at = (size_t)-1; }
    if (kt_measure_gc_mode() == 2 && kt_next_collect_at > 65536) { kt_next_collect_at = 65536; }
    if (kt_allocated_since_collect >= kt_next_collect_at) {
        kt_gc_collect();
    }

    uint8_t *object = NULL;
    uint32_t object_size;
    uint32_t class_index = kt_class_for(size);
    if (class_index < KT_CLASS_COUNT) {
        object_size = kt_size_classes[class_index];
        if (kt_multi) {
            /* A thread takes a whole chunk, which no other thread takes from until a collection:
               a chunk another thread leases, full or not, is passed over. The cursor moves on past
               the chunks passed, as for one thread, and goes back to the head when a lease ends. */
            KThread *thread = kt_running;
            for (KChunk *chunk = kt_class_cursor[class_index]; chunk != NULL;
                 chunk = chunk->next_in_class) {
                if (chunk->lessee != NULL && chunk->lessee != thread) {
                    continue;
                }
                object = (uint8_t *)kt_take_from(chunk);
                if (object != NULL) {
                    kt_class_cursor[class_index] = chunk;
                    kt_lease(thread, class_index, chunk);
                    break;
                }
            }
            if (object == NULL) {
                KChunk *chunk = kt_new_chunk(object_size, KT_CHUNK_BYTES / object_size, false);
                chunk->next_in_class = kt_class_chunks[class_index];
                kt_class_chunks[class_index] = chunk;
                kt_class_cursor[class_index] = chunk;
                kt_lease(thread, class_index, chunk);
                object = (uint8_t *)kt_take_from(chunk);
            }
            if (object == NULL) {
                kt_fail_oom();
            }
            return kt_initialize(object, object_size, type);
        }
        for (KChunk *chunk = kt_class_cursor[class_index]; chunk != NULL;
             chunk = chunk->next_in_class) {
            object = (uint8_t *)kt_take_from(chunk);
            if (object != NULL) {
                kt_class_cursor[class_index] = chunk;
                break;
            }
        }
        if (object == NULL) {
            KChunk *chunk = kt_new_chunk(object_size, KT_CHUNK_BYTES / object_size, false);
            chunk->next_in_class = kt_class_chunks[class_index];
            kt_class_chunks[class_index] = chunk;
            kt_class_cursor[class_index] = chunk;
            object = (uint8_t *)kt_take_from(chunk);
        }
    } else {
        /* One chunk per large object, unmapped when it dies. A size within 15 bytes of the 32-bit
           limit would round up past it and wrap to zero, and a chunk whose object area ends where
           it starts is one no root can ever resolve to: the next collection would unmap it while
           it is held. No object that large can exist, so asking for one is running out of
           memory. */
        if (size > UINT32_MAX - 15u) {
            kt_fail_oom();
        }
        object_size = (size + 15u) & ~15u;
        KChunk *chunk = kt_new_chunk(object_size, 1, true);
        object = (uint8_t *)kt_take_from(chunk);
    }
    if (object == NULL) {
        kt_fail_oom();
    }
    return kt_initialize(object, object_size, type);
}

/* The common case first: a small object, no collection due, and room in the chunk its class last
   allocated from. That chunk is where the slow path would start looking too, so taking from it
   here hands out exactly the slot the slow path would. */
/* ---- LOCAL STUDY: allocations by type and call chain -------------------------------------- */
#define KT_SITE_DEPTH 12
typedef struct {
    const KType *type;
    void *chain[KT_SITE_DEPTH];
    uint64_t objects;
    uint64_t bytes;
} KtAllocSite;
#define KT_SITE_SLOTS (1u << 18)
static KtAllocSite kt_alloc_sites[KT_SITE_SLOTS];

void kt_alloc_profile_dump(void);
static uint64_t kt_profile_total;

static inline void kt_profile_allocation(const KType *type, uint32_t size, void **frame) {
    /* A server never exits: write the whole table again every 2^21 allocations, so the last
       "ALLOC" block in stderr is the current one. */
    if ((++kt_profile_total & ((1u << 18) - 1)) == 0) {
        kt_alloc_profile_dump();
    }
    void *chain[KT_SITE_DEPTH] = {0};
    uint64_t hash = (uint64_t)(uintptr_t)type * 0x9E3779B97F4A7C15ull;
    void **at = frame;
    for (int depth = 0; depth < KT_SITE_DEPTH && at != NULL; depth++) {
        chain[depth] = at[1];
        hash = (hash ^ (uint64_t)(uintptr_t)at[1]) * 0x9E3779B97F4A7C15ull;
        void **next = (void **)at[0];
        if (next <= at || (uintptr_t)next - (uintptr_t)at > (1u << 20)) {
            break;
        }
        at = next;
    }
    uint32_t slot = (uint32_t)(hash >> 40) & (KT_SITE_SLOTS - 1);
    for (;;) {
        KtAllocSite *site = &kt_alloc_sites[slot];
        if (site->type == NULL) {
            site->type = type;
            for (int depth = 0; depth < KT_SITE_DEPTH; depth++) {
                site->chain[depth] = chain[depth];
            }
        }
        if (site->type == type) {
            int same = 1;
            for (int depth = 0; depth < KT_SITE_DEPTH; depth++) {
                same &= site->chain[depth] == chain[depth];
            }
            if (same) {
                site->objects++;
                site->bytes += size;
                return;
            }
        }
        slot = (slot + 1) & (KT_SITE_SLOTS - 1);
    }
}

static void kt_profile_number(uint64_t value, int hex) {
    char text[24];
    int at = 24;
    uint64_t base = hex ? 16 : 10;
    do {
        text[--at] = "0123456789abcdef"[value % base];
        value /= base;
    } while (value != 0);
    kt_sys_write(2, text + at, (size_t)(24 - at));
    kt_sys_write(2, " ", 1);
}

void kt_alloc_profile_dump(void) {
    for (uint32_t slot = 0; slot < KT_SITE_SLOTS; slot++) {
        KtAllocSite *site = &kt_alloc_sites[slot];
        if (site->type == NULL) {
            continue;
        }
        kt_sys_write(2, "ALLOC ", 6);
        kt_profile_number(site->objects, 0);
        kt_profile_number(site->bytes, 0);
        for (int depth = 0; depth < KT_SITE_DEPTH; depth++) {
            kt_profile_number((uint64_t)(uintptr_t)site->chain[depth], 1);
        }
        kt_sys_write(2, site->type->name, site->type->name_length);
        kt_sys_write(2, "\n", 1);
    }
}

void *kt_gc_allocate(const KType *type, uint32_t size) {
    kt_profile_allocation(type, size, (void **)__builtin_frame_address(0));
    if (size <= kt_size_classes[KT_CLASS_COUNT - 1] &&
        kt_allocated_since_collect < kt_next_collect_at) {
        uint32_t class_index =
            kt_class_for(size < sizeof(KObjectHeader) ? (uint32_t)sizeof(KObjectHeader) : size);
        KChunk *chunk = kt_multi ? kt_running->alloc_lease[class_index]
                                 : kt_class_cursor[class_index];
        if (chunk != NULL) {
            uint8_t *object = (uint8_t *)kt_take_from(chunk);
            if (object != NULL) {
                return kt_initialize(object, chunk->object_size, type);
            }
        }
    }
    return kt_gc_allocate_slow(type, size);
}

/* ---- entries of the Kotlin/Native runtime ABI ------------------------------------------------- */

/* `kotlin.native.runtime.GC.collect`, which the standard library declares `external` with
   `@GCUnsafeCall("Kotlin_native_internal_GC_collect")`. The object `GC` is the first argument, as
   every member's receiver is. */
void Kotlin_native_internal_GC_collect(void *receiver) {
    (void)receiver;
    kt_gc_collect();
}

/* The library's export that builds a weak reference object around its referent. The default is
   what a program without the standard library's weak references leaves in place; the library's
   own function replaces it, and the runtime reaches it only through this symbol. */
__attribute__((weak)) KRef makePermanentWeakReferenceImpl(KRef referent) {
    (void)referent;
    return NULL;
}

/* `kotlin.native.ref.getWeakReferenceImpl`, which the standard library declares `external` with
   `@GCUnsafeCall("Konan_getWeakReferenceImpl")`. */
KRef Konan_getWeakReferenceImpl(KRef referent) {
    KRef impl = makePermanentWeakReferenceImpl(referent);
    if (impl == NULL) {
        KT_SYS_FAIL("krusty: the library exports no weak reference object\n");
    }
    kt_weak_reference_type = ((KObjectHeader *)impl)->type;
    kt_weak_register(impl, referent);
    return impl;
}

/* ---- introspection, for tests ---------------------------------------------------------------- */

size_t kt_gc_global_roots(void) { return kt_global_count; }

size_t kt_gc_live_objects(void) {
    size_t objects = 0;
    for (KChunk *chunk = kt_all_chunks; chunk != NULL; chunk = chunk->next_in_heap) {
        objects += kt_chunk_live(chunk);
    }
    return objects;
}

size_t kt_gc_heap_bytes(void) { return kt_heap_bytes; }

size_t kt_gc_live_bytes(void) {
    size_t bytes = 0;
    for (KChunk *chunk = kt_all_chunks; chunk != NULL; chunk = chunk->next_in_heap) {
        bytes += (size_t)kt_chunk_live(chunk) * chunk->object_size;
    }
    return bytes;
}

/* ---- `GC.lastGCInfo` -------------------------------------------------------------------------- */

/* The standard library's `GCInfoBuilder` declares `fill` `external` with
   `@GCUnsafeCall("Kotlin_Internal_GC_GCInfoBuilder_Fill")`, and each setter below
   `@ExportForCppRuntime` under the name used here. The setters defined here are weak no-ops, which
   the library's exports override; a program that never builds a `GCInfoBuilder` carries only these. */
#define KT_GC_INFO_SETTER(name, ...) \
    __attribute__((weak)) void Kotlin_Internal_GC_GCInfoBuilder_##name(void *builder, __VA_ARGS__)

KT_GC_INFO_SETTER(setEpoch, int64_t value) { (void)builder; (void)value; }
KT_GC_INFO_SETTER(setStartTime, int64_t value) { (void)builder; (void)value; }
KT_GC_INFO_SETTER(setEndTime, int64_t value) { (void)builder; (void)value; }
KT_GC_INFO_SETTER(setFirstPauseRequestTime, int64_t value) { (void)builder; (void)value; }
KT_GC_INFO_SETTER(setFirstPauseStartTime, int64_t value) { (void)builder; (void)value; }
KT_GC_INFO_SETTER(setFirstPauseEndTime, int64_t value) { (void)builder; (void)value; }
KT_GC_INFO_SETTER(setPostGcCleanupTime, int64_t value) { (void)builder; (void)value; }
KT_GC_INFO_SETTER(setRootSet, int64_t thread_local, int64_t stack, int64_t global, int64_t stable) {
    (void)builder; (void)thread_local; (void)stack; (void)global; (void)stable;
}
KT_GC_INFO_SETTER(setMarkStats, int64_t marked) { (void)builder; (void)marked; }
KT_GC_INFO_SETTER(setSweepStats, const char *pool, int64_t kept, int64_t swept) {
    (void)builder; (void)pool; (void)kept; (void)swept;
}
KT_GC_INFO_SETTER(setMemoryUsageBefore, const char *pool, int64_t bytes) {
    (void)builder; (void)pool; (void)bytes;
}
KT_GC_INFO_SETTER(setMemoryUsageAfter, const char *pool, int64_t bytes) {
    (void)builder; (void)pool; (void)bytes;
}

void Kotlin_Internal_GC_GCInfoBuilder_Fill(void *builder, int32_t id) {
    /* Only the last collection is kept, and until one has run there is none to report. */
    if (id != 0 || kt_last_collection.epoch == 0) {
        return;
    }
    /* A setter is Kotlin and may allocate, which may collect and replace the statistics. The report
       describes the one collection that was current when it began. */
    const struct KCollectionStats snapshot = kt_last_collection;
    const struct KCollectionStats *last = &snapshot;
    Kotlin_Internal_GC_GCInfoBuilder_setEpoch(builder, last->epoch);
    Kotlin_Internal_GC_GCInfoBuilder_setStartTime(builder, last->start_ns);
    Kotlin_Internal_GC_GCInfoBuilder_setEndTime(builder, last->end_ns);
    Kotlin_Internal_GC_GCInfoBuilder_setFirstPauseRequestTime(builder, last->start_ns);
    Kotlin_Internal_GC_GCInfoBuilder_setFirstPauseStartTime(builder, last->start_ns);
    Kotlin_Internal_GC_GCInfoBuilder_setFirstPauseEndTime(builder, last->end_ns);
    Kotlin_Internal_GC_GCInfoBuilder_setPostGcCleanupTime(builder, last->end_ns);
    Kotlin_Internal_GC_GCInfoBuilder_setRootSet(builder, 0, 0, last->globals, 0);
    Kotlin_Internal_GC_GCInfoBuilder_setMarkStats(builder, last->marked);
    Kotlin_Internal_GC_GCInfoBuilder_setSweepStats(builder, "heap", last->marked, last->swept);
    Kotlin_Internal_GC_GCInfoBuilder_setMemoryUsageBefore(builder, "heap", last->bytes_before);
    Kotlin_Internal_GC_GCInfoBuilder_setMemoryUsageAfter(builder, "heap", last->bytes_after);
}
