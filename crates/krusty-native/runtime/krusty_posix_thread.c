/* krusty native runtime, POSIX layer: threads. The thread pointer and `errno`, `pthread_create`
   and `pthread_join` on the runtime's own `clone`, and mutexes and condition variables on futexes.
   Hand-written freestanding C; see krusty_posix.h. */
#include "krusty_posix.h"

/* ---- the thread pointer ------------------------------------------------------------------------ */

void kt_os_thread_set(KOsThread *block) {
    block->self = block;
#if defined(__x86_64__)
    /* arch_prctl(ARCH_SET_FS, block) */
    kt_syscall(KT_SYS_ARCH_PRCTL, 0x1002, (long)block, 0, 0, 0, 0);
#elif defined(__aarch64__)
    __asm__ volatile("msr tpidr_el0, %0" : : "r"(block) : "memory");
#else
    __asm__ volatile("mv tp, %0" : : "r"(block) : "memory");
#endif
}

/* The program's first thread's block. */
__attribute__((used)) static KOsThread kt_main_os_thread = {.running = 1};

/* ---- the blocks of a dynamic image ----------------------------------------------------------- */

/* The C library owns a dynamic image's thread pointer, so a thread's block there is found by that
   pointer's value, which is the thread's own for as long as it runs. A thread has an entry from the
   time it begins or binds a record; a later thread the C library gives the same pointer takes the
   entry over. Entries are only ever added, so a reader needs no lock. */
typedef struct KLibraryThread {
    uintptr_t pointer;
    struct KLibraryThread *next;
    KOsThread block;
} KLibraryThread;

#define KT_LIBRARY_THREAD_BUCKETS 1024
#define KT_LIBRARY_THREAD_HASH 0x61C88647
#define KT_TEXT(value) #value
#define KT_EXPANDED_TEXT(value) KT_TEXT(value)

_Static_assert(offsetof(KLibraryThread, pointer) == 0 && offsetof(KLibraryThread, next) == 8 &&
                   offsetof(KLibraryThread, block) == 16,
               "kt_thread_block_preserved reads an entry at these offsets");

__attribute__((used)) static KLibraryThread *kt_library_threads[KT_LIBRARY_THREAD_BUCKETS];

/* The word at the thread pointer's own address: on a thread of the runtime's, its block. */
static uintptr_t kt_thread_pointer_word(void) {
    uintptr_t word;
#if defined(__x86_64__)
    __asm__("movq %%fs:0, %0" : "=r"(word));
#elif defined(__aarch64__)
    __asm__("mrs %0, tpidr_el0" : "=r"(word));
#else
    __asm__("mv %0, tp" : "=r"(word));
#endif
    return word;
}

static size_t kt_library_thread_bucket(uintptr_t pointer) {
    return (size_t)(((uint64_t)pointer * KT_LIBRARY_THREAD_HASH) >> 32) %
           KT_LIBRARY_THREAD_BUCKETS;
}

static KOsThread *kt_library_thread_find(uintptr_t pointer) {
    KLibraryThread *entry = __atomic_load_n(&kt_library_threads[kt_library_thread_bucket(pointer)],
                                            __ATOMIC_ACQUIRE);
    while (entry != NULL && entry->pointer != pointer) {
        entry = entry->next;
    }
    return entry != NULL ? &entry->block : NULL;
}

/* The calling thread's block in a dynamic image, added on first use. */
static KOsThread *kt_library_thread_block(void) {
    uintptr_t pointer = kt_thread_pointer_word();
    KOsThread *block = kt_library_thread_find(pointer);
    if (block != NULL) {
        return block;
    }
    KLibraryThread *entry = (KLibraryThread *)kt_map(sizeof(KLibraryThread));
    entry->pointer = pointer;
    entry->block.running = 1;
    KLibraryThread **bucket = &kt_library_threads[kt_library_thread_bucket(pointer)];
    entry->next = __atomic_load_n(bucket, __ATOMIC_RELAXED);
    while (!__atomic_compare_exchange_n(bucket, &entry->next, entry, true, __ATOMIC_RELEASE,
                                        __ATOMIC_RELAXED)) {
    }
    return &entry->block;
}

KOsThread *kt_os_thread_self(void) {
    /* Every thread of a static image has its thread pointer on a block of the runtime's before it
       runs a line of the program, the first one in `_start`; the word there is that block. */
    uintptr_t word = kt_thread_pointer_word();
    return kt_loader_started ? kt_library_thread_find(word) : (KOsThread *)word;
}

#if defined(__x86_64__)
/* Stores the running thread's block at `*%rdi`, for compiled code under `-Xnative-parallel`. It is
   called with `preserve_all`, which allows no result, so it leaves every register as it found it
   (the flags excepted). In a dynamic image it walks the entries as `kt_library_thread_find` does;
   a thread that runs Kotlin code has one. */
__asm__(".text\n"
        ".globl kt_thread_block_preserved\n"
        ".type kt_thread_block_preserved, @function\n"
        "kt_thread_block_preserved:\n"
        "  pushq %rax\n"
        "  movq %fs:0, %rax\n"
        "  cmpb $0, kt_loader_started(%rip)\n"
        "  je 3f\n"
        "  pushq %rcx\n"
        "  pushq %rdx\n"
        "  imulq $" KT_EXPANDED_TEXT(KT_LIBRARY_THREAD_HASH) ", %rax, %rcx\n"
        "  shrq $32, %rcx\n"
        "  andl $(" KT_EXPANDED_TEXT(KT_LIBRARY_THREAD_BUCKETS) " - 1), %ecx\n"
        "  leaq kt_library_threads(%rip), %rdx\n"
        "  movq (%rdx,%rcx,8), %rcx\n"
        "1:\n"
        "  cmpq %rax, (%rcx)\n"
        "  je 2f\n"
        "  movq 8(%rcx), %rcx\n"
        "  jmp 1b\n"
        "2:\n"
        "  leaq 16(%rcx), %rax\n"
        "  popq %rdx\n"
        "  popq %rcx\n"
        "3:\n"
        "  movq %rax, (%rdi)\n"
        "  popq %rax\n"
        "  ret\n"
        ".size kt_thread_block_preserved, .-kt_thread_block_preserved\n");
#endif

KRef *kt_thread_pending(void) { return (KRef *)&kt_os_thread_self()->pending; }
/* What `errno` is on a thread with no block of its own: shared, so wrong only for a thread that
   foreign code started without the layer and that races another such thread. */
static int kt_shared_error;

__attribute__((weak)) int *__errno_location(void) {
    KOsThread *self = kt_os_thread_self();
    return self != NULL ? &self->error : &kt_shared_error;
}

/* The runtime's hooks: the program's first thread and every thread `kt_thread_start` makes get a
   block of their own. These replace the runtime's do-nothing defaults. In a dynamic image the C
   library owns the thread pointer and starts the threads, so the block is found by it. */
void kt_os_thread_begin(void) {
    if (kt_loader_started) {
        kt_library_thread_block();
        return;
    }
    static bool main_thread_set;
    if (!main_thread_set) {
        main_thread_set = true;
        kt_os_thread_set(&kt_main_os_thread);
        return;
    }
    /* A thread `kt_thread_start` cloned: it inherited its parent's pointer, and needs its own. */
    KOsThread *block = (KOsThread *)kt_map(sizeof(KOsThread));
    block->running = 1;
    kt_os_thread_set(block);
}

void kt_os_thread_bind(KThread *thread) {
    KOsThread *block = kt_loader_started ? kt_library_thread_block() : kt_os_thread_self();
    if (block != NULL) {
        block->record = thread;
    }
}

void kt_os_thread_end(void) {
    KOsThread *self = kt_os_thread_self();
    if (kt_loader_started) {
        /* The entry stays for the next thread with this pointer. */
        self->record = NULL;
        self->pending = NULL;
        return;
    }
    if (self != &kt_main_os_thread && self->mapping == NULL) {
        /* Nothing reads the thread pointer between here and the thread's end. */
        kt_unmap(self, sizeof(KOsThread));
    }
}

/* ---- pthread_create and pthread_join ----------------------------------------------------------- */

#define KT_PTHREAD_STACK_BYTES ((size_t)8 * 1024 * 1024)
#define KT_PAGE_BYTES ((size_t)4096)

/* Every `pthread_*` definition of the layer is weak. In a dynamic image the C library provides
   them all, so a handle, attribute or condition variable one of them wrote is never read by a
   definition of the other provider. */

/* glibc's pthread_attr_t is opaque and larger than this; the layer keeps its own two fields in
   its first bytes. Zero means "the default" for both, which is what `pthread_attr_init` writes. */
typedef struct {
    size_t stack_bytes;
    int detached;
} KThreadAttributes;

__attribute__((weak)) int pthread_attr_init(void *attributes) {
    KThreadAttributes *own = (KThreadAttributes *)attributes;
    own->stack_bytes = 0;
    own->detached = 0;
    return 0;
}

__attribute__((weak)) int pthread_attr_destroy(void *attributes) {
    (void)attributes;
    return 0;
}

__attribute__((weak)) int pthread_attr_setstacksize(void *attributes, size_t bytes) {
    if (bytes < 16384) {
        return KT_EINVAL;
    }
    ((KThreadAttributes *)attributes)->stack_bytes = bytes;
    return 0;
}

__attribute__((weak)) int pthread_attr_setdetachstate(void *attributes, int state) {
    if (state != 0 && state != 1) {
        return KT_EINVAL;
    }
    ((KThreadAttributes *)attributes)->detached = state;
    return 0;
}

/* Detached threads that have ended, or are about to: a thread cannot unmap the stack it runs on,
   so the next `pthread_create` frees the mappings of those the kernel has finished with. */
static KOsThread *kt_finished_threads;

static void kt_free_os_thread(KOsThread *thread) { kt_unmap(thread->mapping, thread->mapping_bytes); }

static void kt_queue_finished(KOsThread *thread);

static void kt_reap_finished_threads(void) {
    KOsThread *finished = __atomic_exchange_n(&kt_finished_threads, NULL, __ATOMIC_ACQUIRE);
    while (finished != NULL) {
        KOsThread *next = finished->next_finished;
        if (__atomic_load_n(&finished->running, __ATOMIC_ACQUIRE) == 0) {
            kt_free_os_thread(finished);
        } else {
            /* Still on its way out: back on the list for a later look. */
            kt_queue_finished(finished);
        }
        finished = next;
    }
}

static void kt_queue_finished(KOsThread *thread) {
    thread->next_finished = __atomic_load_n(&kt_finished_threads, __ATOMIC_RELAXED);
    while (!__atomic_compare_exchange_n(&kt_finished_threads, &thread->next_finished, thread, true,
                                        __ATOMIC_RELEASE, __ATOMIC_RELAXED)) {
    }
}

__attribute__((noreturn)) static void kt_os_thread_finish(KOsThread *self, void *result) {
    self->result = result;
    if (self->lifetime != NULL) {
        /* Whether the routine returned or called `pthread_exit`. */
        kt_thread_lifetime_end(self->lifetime);
        self->lifetime = NULL;
    }
    uint32_t joinable = KT_OS_THREAD_JOINABLE;
    if (!__atomic_compare_exchange_n(&self->ownership, &joinable, KT_OS_THREAD_FINISHED, false,
                                     __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        /* Detached first: nobody will join it, so the next `pthread_create` frees it. */
        kt_queue_finished(self);
    }
    kt_sys_exit_thread();
}

__attribute__((noreturn)) static void kt_os_thread_main(void *start) {
    KOsThread *self = (KOsThread *)start;
    kt_os_thread_set(self);
    /* The runtime's record of the thread lasts as long as the thread, so Kotlin run by the routine
       keeps its thread-local objects across every callback into it. */
    self->lifetime = kt_thread_lifetime_begin();
    self->record = self->lifetime;
    kt_os_thread_finish(self, self->routine(self->argument));
}

__attribute__((weak)) int pthread_create(KOsThread **thread, const void *attributes, void *(*routine)(void *),
                   void *argument) {
    kt_reap_finished_threads();
    const KThreadAttributes *own = (const KThreadAttributes *)attributes;
    size_t stack_bytes = own != NULL && own->stack_bytes != 0 ? own->stack_bytes
                                                               : KT_PTHREAD_STACK_BYTES;
    size_t mapping_bytes = (stack_bytes + sizeof(KOsThread) + KT_PAGE_BYTES - 1) &
                           ~(KT_PAGE_BYTES - 1);
    long mapped = kt_syscall(KT_SYS_MMAP, 0, (long)mapping_bytes, 3, 0x22, -1, 0);
    if ((unsigned long)mapped > (unsigned long)-4096L) {
        return (int)-mapped;
    }
    /* The block at the top of the mapping, the stack growing down from just below it. */
    KOsThread *block = (KOsThread *)((char *)mapped + mapping_bytes - sizeof(KOsThread));
    block->mapping = (void *)mapped;
    block->mapping_bytes = mapping_bytes;
    block->routine = routine;
    block->argument = argument;
    block->ownership = own != NULL && own->detached != 0 ? KT_OS_THREAD_DETACHED
                                                         : KT_OS_THREAD_JOINABLE;
    block->running = 1;
    void *stack_top = (void *)((uintptr_t)block & ~(uintptr_t)15);
    long started = kt_clone(KT_CLONE_THREAD_FLAGS, stack_top, &block->running, kt_os_thread_main,
                            block);
    if (started < 0) {
        kt_unmap((void *)mapped, mapping_bytes);
        return (int)-started;
    }
    *thread = block;
    return 0;
}

static void kt_wait_for_end(KOsThread *thread) {
    uint32_t running;
    while ((running = __atomic_load_n(&thread->running, __ATOMIC_ACQUIRE)) != 0) {
        kt_sys_futex_wait_shared(&thread->running, running);
    }
}

__attribute__((weak)) int pthread_join(KOsThread *thread, void **result) {
    kt_wait_for_end(thread);
    if (result != NULL) {
        *result = thread->result;
    }
    kt_free_os_thread(thread);
    return 0;
}

__attribute__((weak)) int pthread_detach(KOsThread *thread) {
    uint32_t joinable = KT_OS_THREAD_JOINABLE;
    if (!__atomic_compare_exchange_n(&thread->ownership, &joinable, KT_OS_THREAD_DETACHED, false,
                                     __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        /* Its routine returned first, so it did not queue itself: free it here, once the kernel
           is done with its stack. */
        kt_wait_for_end(thread);
        kt_free_os_thread(thread);
    }
    return 0;
}

__attribute__((weak)) KOsThread *pthread_self(void) { return kt_os_thread_self(); }

__attribute__((weak)) int pthread_equal(KOsThread *left, KOsThread *right) { return left == right; }

__attribute__((weak)) __attribute__((noreturn)) void pthread_exit(void *result) {
    KOsThread *self = kt_os_thread_self();
    if (self == &kt_main_os_thread) {
        kt_sys_exit_thread();
    }
    kt_os_thread_finish(self, result);
}

/* ---- mutexes -----------------------------------------------------------------------------------

   glibc's pthread_mutex_t, field for field where the layer reads one: `__lock` at 0 (0 free, 1
   held, 2 held with sleepers: Drepper's "Futexes Are Tricky", mutex2), `__count` at 4, `__owner` at
   8, `__nusers` at 12 and `__kind` at 16, which is the same offset on every supported target. The
   all-zero PTHREAD_MUTEX_INITIALIZER is a normal mutex, and the _NP initializers differ only in
   `__kind`, so a statically initialised mutex needs no call. */

typedef struct {
    uint32_t lock;
    uint32_t count;
    int owner;
    uint32_t users;
    int kind;
} KMutex;

#define KT_MUTEX_NORMAL 0
#define KT_MUTEX_RECURSIVE 1
#define KT_MUTEX_ERRORCHECK 2
#define KT_MUTEX_ADAPTIVE 3
/* The attribute's bits above the type: protocol, priority ceiling, robustness, sharing. */
#define KT_MUTEX_ATTRIBUTE_FLAG_BITS 0xf0fff000u
/* `__kind` carries the same flags in the mutex; only the type decides what the layer does. */
#define KT_MUTEX_KIND_TYPE_MASK 3

__attribute__((weak)) int pthread_mutexattr_init(int *attributes) {
    *attributes = 0;
    return 0;
}

__attribute__((weak)) int pthread_mutexattr_destroy(int *attributes) {
    (void)attributes;
    return 0;
}

__attribute__((weak)) int pthread_mutexattr_settype(int *attributes, int type) {
    if (type < KT_MUTEX_NORMAL || type > KT_MUTEX_ADAPTIVE) {
        return KT_EINVAL;
    }
    *attributes = (int)(((unsigned)*attributes & KT_MUTEX_ATTRIBUTE_FLAG_BITS) | (unsigned)type);
    return 0;
}

__attribute__((weak)) int pthread_mutexattr_gettype(const int *attributes, int *type) {
    *type = (int)((unsigned)*attributes & ~KT_MUTEX_ATTRIBUTE_FLAG_BITS);
    return 0;
}

__attribute__((weak)) int pthread_mutex_init(KMutex *mutex, const int *attributes) {
    *mutex = (KMutex){0};
    mutex->kind = attributes != NULL ? (int)((unsigned)*attributes & ~KT_MUTEX_ATTRIBUTE_FLAG_BITS)
                                     : KT_MUTEX_NORMAL;
    return 0;
}

__attribute__((weak)) int pthread_mutex_destroy(KMutex *mutex) {
    if (__atomic_load_n(&mutex->users, __ATOMIC_RELAXED) != 0) {
        return KT_EBUSY;
    }
    /* glibc poisons `__kind` so that a later use of a destroyed mutex fails. */
    mutex->kind = -1;
    return 0;
}

static int kt_mutex_type(const KMutex *mutex) { return mutex->kind & KT_MUTEX_KIND_TYPE_MASK; }

/* Takes the lock word, asleep on it while another thread holds it; `contended` starts from "held
   with sleepers", for a thread that may have woken one behind it. */
static void kt_mutex_take_lock(uint32_t *word, bool contended) {
    uint32_t seen = 0;
    if (!contended &&
        __atomic_compare_exchange_n(word, &seen, 1, false, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) {
        return;
    }
    if (contended || seen != 2) {
        seen = __atomic_exchange_n(word, 2, __ATOMIC_ACQUIRE);
    }
    while (seen != 0) {
        kt_sys_futex_wait(word, 2);
        seen = __atomic_exchange_n(word, 2, __ATOMIC_ACQUIRE);
    }
}

static int kt_mutex_lock(KMutex *mutex, bool contended) {
    int type = kt_mutex_type(mutex);
    if (type == KT_MUTEX_NORMAL || type == KT_MUTEX_ADAPTIVE) {
        kt_mutex_take_lock(&mutex->lock, contended);
        __atomic_fetch_add(&mutex->users, 1, __ATOMIC_RELAXED);
        return 0;
    }
    int self = (int)kt_sys_gettid();
    if (__atomic_load_n(&mutex->owner, __ATOMIC_RELAXED) == self) {
        if (type == KT_MUTEX_ERRORCHECK) {
            return KT_EDEADLK;
        }
        if (mutex->count + 1 == 0) {
            return KT_EAGAIN;
        }
        mutex->count++;
        return 0;
    }
    kt_mutex_take_lock(&mutex->lock, contended);
    __atomic_store_n(&mutex->owner, self, __ATOMIC_RELAXED);
    mutex->count = 1;
    __atomic_fetch_add(&mutex->users, 1, __ATOMIC_RELAXED);
    return 0;
}

__attribute__((weak)) int pthread_mutex_lock(KMutex *mutex) { return kt_mutex_lock(mutex, false); }

__attribute__((weak)) int pthread_mutex_trylock(KMutex *mutex) {
    int type = kt_mutex_type(mutex);
    uint32_t seen = 0;
    if (type == KT_MUTEX_NORMAL || type == KT_MUTEX_ADAPTIVE) {
        if (!__atomic_compare_exchange_n(&mutex->lock, &seen, 1, false, __ATOMIC_ACQUIRE,
                                         __ATOMIC_RELAXED)) {
            return KT_EBUSY;
        }
        __atomic_fetch_add(&mutex->users, 1, __ATOMIC_RELAXED);
        return 0;
    }
    int self = (int)kt_sys_gettid();
    if (__atomic_load_n(&mutex->owner, __ATOMIC_RELAXED) == self && type == KT_MUTEX_RECURSIVE) {
        if (mutex->count + 1 == 0) {
            return KT_EAGAIN;
        }
        mutex->count++;
        return 0;
    }
    if (!__atomic_compare_exchange_n(&mutex->lock, &seen, 1, false, __ATOMIC_ACQUIRE,
                                     __ATOMIC_RELAXED)) {
        return KT_EBUSY;
    }
    __atomic_store_n(&mutex->owner, self, __ATOMIC_RELAXED);
    mutex->count = 1;
    __atomic_fetch_add(&mutex->users, 1, __ATOMIC_RELAXED);
    return 0;
}

__attribute__((weak)) int pthread_mutex_unlock(KMutex *mutex) {
    int type = kt_mutex_type(mutex);
    if (type == KT_MUTEX_RECURSIVE || type == KT_MUTEX_ERRORCHECK) {
        if (__atomic_load_n(&mutex->owner, __ATOMIC_RELAXED) != (int)kt_sys_gettid() ||
            mutex->lock == 0) {
            return KT_EPERM;
        }
        if (type == KT_MUTEX_RECURSIVE && --mutex->count != 0) {
            return 0;
        }
        __atomic_store_n(&mutex->owner, 0, __ATOMIC_RELAXED);
    }
    __atomic_fetch_sub(&mutex->users, 1, __ATOMIC_RELAXED);
    if (__atomic_exchange_n(&mutex->lock, 0, __ATOMIC_RELEASE) == 2) {
        kt_sys_futex_wake(&mutex->lock, 1);
    }
    return 0;
}

/* ---- condition variables -----------------------------------------------------------------------

   glibc's pthread_cond_t (48 bytes), of which the layer reads two words. The first, zeroed by
   PTHREAD_COND_INITIALIZER, is a sequence number every signal advances: a waiter reads it before it
   releases the mutex and sleeps only while it is unchanged, so a signal between the two is never
   lost. Waking can be spurious, which POSIX allows: the caller re-checks its predicate.

   The other word holds the clock `pthread_condattr_setclock` chose (0 REALTIME, 1 MONOTONIC), the
   clock `pthread_cond_timedwait`'s deadline is on. glibc has moved it between releases, so the
   layer pins the layout of the Kotlin/Native sysroot of each target instead of the build host's:

   - x86_64, glibc 2.19: `__nwaiters`, byte 40, the clock in bit 0 and the waiter count above it.
   - aarch64 (glibc 2.25) and riscv64 (a later glibc, the same layout until 2.42): `__wrefs`, byte
     36, the clock in bit 1.

   Only this layer reads it back, and the zero initialiser is REALTIME in every layout. */

/* The attribute (`pthread_condattr_t`) keeps the clock in bit 1 in every glibc. */
#define KT_COND_ATTRIBUTE_CLOCK_SHIFT 1
#define KT_COND_CLOCK_MASK 1

typedef struct {
    uint32_t sequence;
    uint32_t words[11];
} KCondition;

_Static_assert(sizeof(KCondition) == 48, "glibc's pthread_cond_t");

static uint32_t *kt_condition_clock_word(KCondition *condition) {
    return (uint32_t *)((char *)condition + KT_COND_CLOCK_WORD_BYTE);
}

__attribute__((weak)) int pthread_condattr_init(int *attributes) {
    *attributes = 0;
    return 0;
}

__attribute__((weak)) int pthread_condattr_destroy(int *attributes) {
    (void)attributes;
    return 0;
}

__attribute__((weak)) int pthread_condattr_setclock(int *attributes, int clock) {
    if (clock != KT_CLOCK_REALTIME_ID && clock != KT_CLOCK_MONOTONIC_ID) {
        return KT_EINVAL;
    }
    *attributes = (*attributes & ~(KT_COND_CLOCK_MASK << KT_COND_ATTRIBUTE_CLOCK_SHIFT)) |
                  (clock << KT_COND_ATTRIBUTE_CLOCK_SHIFT);
    return 0;
}

__attribute__((weak)) int pthread_condattr_getclock(const int *attributes, int *clock) {
    *clock = (*attributes >> KT_COND_ATTRIBUTE_CLOCK_SHIFT) & KT_COND_CLOCK_MASK;
    return 0;
}

__attribute__((weak)) int pthread_cond_init(KCondition *condition, const int *attributes) {
    *condition = (KCondition){0};
    if (attributes != NULL) {
        uint32_t clock = (uint32_t)((*attributes >> KT_COND_ATTRIBUTE_CLOCK_SHIFT) & KT_COND_CLOCK_MASK);
        *kt_condition_clock_word(condition) = clock << KT_COND_CLOCK_SHIFT;
    }
    return 0;
}

__attribute__((weak)) int pthread_cond_destroy(KCondition *condition) {
    (void)condition;
    return 0;
}

static int kt_condition_clock(KCondition *condition) {
    return (int)(*kt_condition_clock_word(condition) >> KT_COND_CLOCK_SHIFT) & KT_COND_CLOCK_MASK;
}

/* The wait both entry points share. `deadline` is absolute on the condition's clock, or NULL for
   none; the mutex is held again when it returns, whatever the answer. */
static int kt_condition_wait(KCondition *condition, KMutex *mutex, const KTimespec *deadline) {
    uint32_t sequence = __atomic_load_n(&condition->sequence, __ATOMIC_RELAXED);
    pthread_mutex_unlock(mutex);
    long answer = 0;
    if (deadline == NULL) {
        kt_sys_futex_wait(&condition->sequence, sequence);
    } else {
        long operation = KT_FUTEX_WAIT_BITSET | KT_FUTEX_PRIVATE_FLAG |
                         (kt_condition_clock(condition) == KT_CLOCK_REALTIME_ID ? KT_FUTEX_CLOCK_REALTIME
                                                                             : 0);
        answer = kt_syscall(KT_SYS_FUTEX, (long)&condition->sequence, operation, (long)sequence,
                            (long)deadline, 0, KT_FUTEX_BITSET_MATCH_ANY);
    }
    /* Taken back as contended: another waiter may be asleep on the mutex behind this one. */
    kt_mutex_lock(mutex, true);
    return answer == -KT_ETIMEDOUT ? KT_ETIMEDOUT : 0;
}

__attribute__((weak)) int pthread_cond_wait(KCondition *condition, KMutex *mutex) {
    return kt_condition_wait(condition, mutex, NULL);
}

__attribute__((weak)) int pthread_cond_timedwait(KCondition *condition, KMutex *mutex, const KTimespec *deadline) {
    if (deadline->tv_nsec < 0 || deadline->tv_nsec >= 1000000000L) {
        return KT_EINVAL;
    }
    return kt_condition_wait(condition, mutex, deadline);
}

__attribute__((weak)) int pthread_cond_signal(KCondition *condition) {
    __atomic_fetch_add(&condition->sequence, 1, __ATOMIC_RELEASE);
    kt_sys_futex_wake(&condition->sequence, 1);
    return 0;
}

__attribute__((weak)) int pthread_cond_broadcast(KCondition *condition) {
    __atomic_fetch_add(&condition->sequence, 1, __ATOMIC_RELEASE);
    kt_sys_futex_wake(&condition->sequence, 0x7fffffff);
    return 0;
}

int sched_yield(void) { return (int)kt_posix_result(kt_syscall(KT_SYS_SCHED_YIELD, 0, 0, 0, 0, 0, 0)); }
