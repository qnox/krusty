/* Non-ASCII string index checkpoints and the kept `hashCode` of long non-ASCII strings. */
#include "krusty_internal.h"

/* Units between two checkpoints of a string's table. A lookup on non-ASCII text walks at most this
   many units from a checkpoint, however far it is from the start, the end and the last lookup. */
#define KT_CHECKPOINT_SPAN 128

/* The table starts with the string's kept hash: one word, read and written whole, holding the hash
   with bit 32 set, or zero while none is kept. */
#define KT_CHECKPOINTS_HASH_BYTES 8
_Static_assert(sizeof(KByteArray) % _Alignof(uint64_t) == 0, "the kept hash must be aligned");

/* The most bytes of non-ASCII text that are hashed again on every call rather than kept. */
#define KT_HASH_AGAIN_BYTES 128

/* The side table of `self`, built on first use. After the kept hash, entry `k` is the (unit, byte)
   pair of the first character starting at or after unit `k * KT_CHECKPOINT_SPAN`, each half an
   int32 in a heap byte array: one pair per span, so about 6% of the units. The text is immutable
   and a table is complete before it is published, so two threads that both build one publish equal
   tables. */
static KRef kt_string_checkpoints(KRef self, const char *bytes, kt_int byte_length, kt_int units) {
    KString *string = (KString *)self;
    KRef built = __atomic_load_n(&string->checkpoints, __ATOMIC_ACQUIRE);
    if (built != NULL) {
        return built;
    }
    kt_int entries = units / KT_CHECKPOINT_SPAN + 1;
    KByteArray *table = kt_bytes_new(KT_CHECKPOINTS_HASH_BYTES + entries * 8);
    /* The allocation may collect; the text is read through `bytes`, which `self` keeps alive. */
    memset(kt_bytes_of(table), 0, KT_CHECKPOINTS_HASH_BYTES);
    char *out = kt_bytes_of(table) + KT_CHECKPOINTS_HASH_BYTES;
    kt_int next = 0;
    kt_int unit = 0;
    kt_int at = 0;
    while (next < entries) {
        if (at >= byte_length) {
            unit = units;
            at = byte_length;
        }
        if (unit >= next * KT_CHECKPOINT_SPAN) {
            int32_t pair[2] = {unit, at};
            memcpy(out + (size_t)next * 8, pair, 8);
            next++;
            continue;
        }
        unsigned char lead = (unsigned char)bytes[at];
        kt_int width = lead < 0x80u ? 1 : lead < 0xE0u ? 2 : lead < 0xF0u ? 3 : 4;
        unit += width == 4 ? 2 : 1;
        at += width;
    }
    __atomic_store_n(&string->checkpoints, (KRef)table, __ATOMIC_RELEASE);
    return (KRef)table;
}

bool kt_string_kept_long_hash(KRef self, uint32_t *hash) {
    if (self->as.string.byte_length <= KT_HASH_AGAIN_BYTES) {
        return false;
    }
    KRef table = __atomic_load_n(&((KString *)self)->checkpoints, __ATOMIC_ACQUIRE);
    if (table == NULL) {
        return false;
    }
    uint64_t kept = __atomic_load_n((uint64_t *)kt_bytes_of((KByteArray *)table), __ATOMIC_RELAXED);
    *hash = (uint32_t)kept;
    return kept != 0;
}

/* Two threads may each build and publish a table; the one replaced takes its hash with it, and the
   next call keeps the same value again. */
void kt_string_keep_long_hash(KRef self, uint32_t hash) {
    kt_int byte_length = self->as.string.byte_length;
    if (byte_length <= KT_HASH_AGAIN_BYTES) {
        return;
    }
    KRef table = kt_string_checkpoints(self, self->as.string.bytes, byte_length,
                                       kt_string_length(self));
    __atomic_store_n((uint64_t *)kt_bytes_of((KByteArray *)table), ((uint64_t)1 << 32) | hash,
                     __ATOMIC_RELAXED);
}

void kt_string_checkpoint_place(KRef self, const char *bytes, kt_int byte_length, kt_int units,
                                kt_int index, kt_int distance, kt_int *near_unit,
                                kt_int *near_at) {
    if (distance <= KT_CHECKPOINT_SPAN) {
        return;
    }
    /* Far from every known place: start from the checkpoint at or before `index`. */
    KRef table = kt_string_checkpoints(self, bytes, byte_length, units);
    const char *entries = kt_bytes_of((KByteArray *)table) + KT_CHECKPOINTS_HASH_BYTES;
    kt_int slot = index / KT_CHECKPOINT_SPAN;
    int32_t pair[2];
    memcpy(pair, entries + (size_t)slot * 8, 8);
    if (pair[0] > index && slot > 0) {
        memcpy(pair, entries + (size_t)(slot - 1) * 8, 8);
    }
    *near_unit = pair[0];
    *near_at = pair[1];
}
