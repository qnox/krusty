/* krusty native runtime: the threads that run Kotlin, and the mutator lock they share. Hand-written
   freestanding C; build.rs compiles it into the runtime for every target.

   A thread runs Kotlin either because the runtime started it (`kt_thread_start`, Go's way: the
   kernel's `clone`, no C library) or because foreign code did and called into Kotlin (a
   `pthread_create` start routine, when a program links a C library). Either way it shares one heap
   with every other. What keeps that heap and the rest of the runtime's state consistent is one
   lock: a thread HOLDS it while it runs Kotlin code or the runtime, and RELEASES it while it is in
   foreign code, which is where a thread blocks (a read, an accept, a wait on a mutex). So at most
   one thread mutates the heap at a time, and every other thread is parked at a known point with a
   known stack.

   That is what lets the collector stay a stop-the-world mark-sweep with no safepoints: a thread
   that collects holds the lock, so every other attached thread is released, and each one recorded
   where its Kotlin frames end and what its callee-saved registers held when it let go. The roots of
   a collection are the collector's own stack and registers, as before, plus each released thread's
   recorded registers and the stack between its recorded pointer and its bottom.

   The one slot generated code reads after every call, `kt_pending`, stays a plain global for the
   same reason: only the holder runs Kotlin, so the slot is the holder's, and it is saved into the
   thread on release and restored on acquisition.

   Two ways in and out, each a pair:

   * `kt_native_enter` / `kt_native_leave` bracket a call from Kotlin into foreign code. The thread
     stays attached and its Kotlin frames stay roots while it is away.
   * `kt_callback_enter` / `kt_callback_leave` bracket a call from foreign code into Kotlin. A
     thread the runtime has not seen is attached for the duration; a thread already in a
     `kt_native_enter` (a callback from the C function it called) re-enters as itself. */
#include "krusty_internal.h"

#if defined(__APPLE__) || defined(_WIN32)
static void kt_thread_main(void *start);
#endif

#if defined(__APPLE__)
#include "krusty_darwin_threads.h"
#elif defined(_WIN32)
#include "krusty_windows_threads.h"
#else

/* ---- the lock ----------------------------------------------------------------------------------

   A futex mutex: 0 free, 1 held, 2 held with waiters (Drepper, "Futexes Are Tricky", mutex 2). The
   futex is a system call, not libc, so the lock is the same whether or not the program links a C
   library. */

static uint32_t kt_mutator_lock;

/* A thread that has waited a whole slice for the lock asks the holder to give it up: the holder
   polls this word at every loop back edge (a load and a branch, nothing else), and when it is set
   the holder calls `kt_safepoint_yield`. A thread that is woken by the unlock in time never sets it,
   so a program whose threads block (a read, a wait) never makes a holder yield. */
#define KT_SLICE_MICROS 2000
#define KT_HANDOFF_MICROS 30

uint64_t kt_safepoint_requested;

/* Whether the holder is in foreign code. A thread that wants the lock then takes it from the holder
   (one compare-and-swap, nothing to sleep on) instead of waiting for it to come back. A foreign
   call is most often short (a read of ready data, a write), so releasing the lock there and waking
   a sleeper made a thread hand the lock to a thread that had to be woken from another core, while
   the holder returned and went to sleep in turn. Handing it over by a swap costs neither a wake-up
   nor a context switch, and a holder that comes back before anyone took the lock just swaps the
   word back and goes on. */
static uint32_t kt_holder_away;

static bool kt_take_from_away_holder(void) {
    uint32_t away = 1;
    return __atomic_compare_exchange_n(&kt_holder_away, &away, 0, false, __ATOMIC_ACQ_REL,
                                       __ATOMIC_RELAXED);
}

#if defined(__x86_64__)
#define kt_cpu_relax() __builtin_ia32_pause()
#elif defined(__aarch64__)
#define kt_cpu_relax() __asm__ __volatile__("yield")
#else
#define kt_cpu_relax() __asm__ __volatile__("" ::: "memory")
#endif

/* A thread that wants the lock looks for it for a while before it sleeps: the holder most often
   gives it up within a few microseconds, to a short foreign call, and a thread that sleeps has to be
   woken from another core. While one looks, the holder does not wake a sleeper. */
#define KT_SPIN_ROUNDS 2000
static uint32_t kt_spinners;

static bool kt_spin_for_lock(void) {
    __atomic_add_fetch(&kt_spinners, 1, __ATOMIC_SEQ_CST);
    bool got = false;
    for (int round = 0; round < KT_SPIN_ROUNDS && !got; round++) {
        if (__atomic_load_n(&kt_holder_away, __ATOMIC_RELAXED) == 1 &&
            kt_take_from_away_holder()) {
            got = true;
        } else if (__atomic_load_n(&kt_mutator_lock, __ATOMIC_RELAXED) == 0) {
            uint32_t free = 0;
            got = __atomic_compare_exchange_n(&kt_mutator_lock, &free, 1, false, __ATOMIC_ACQUIRE,
                                              __ATOMIC_RELAXED);
        }
        if (!got) {
            kt_cpu_relax();
        }
    }
    __atomic_sub_fetch(&kt_spinners, 1, __ATOMIC_SEQ_CST);
    return got;
}

/* Whether a waiting thread is timing its wait. Only that one asks the holder to hand the lock over
   once it has waited a slice, as in Go's sync.Mutex, where the waiter at the front of the queue
   alone puts the mutex into starvation mode: with dozens of waiters each timing its own wait, some
   waiter timed out every few microseconds and the holder gave the lock up at every poll. The other
   waiters sleep until a wake-up. */
static uint32_t kt_timed_waiter;

/* A waiter that did not get the claim does not sleep without a limit: the timed waiter may give the
   claim up, and wake a sleeper, between this waiter's failed claim and its sleep, and the wake-up
   then finds nobody asleep. With nobody timing, a holder that loops in Kotlin until this waiter
   has run would never be asked to hand the lock over. After this long the waiter looks at the claim
   again. It does not ask for the lock on that account: only the timed waiter does, so the holder
   is not asked at every wake-up of a crowd of waiters. */
#define KT_RECLAIM_MICROS (8 * KT_SLICE_MICROS)

static void kt_lock(void) {
    uint32_t state = 0;
    if (__atomic_compare_exchange_n(&kt_mutator_lock, &state, 1, false, __ATOMIC_ACQUIRE,
                                    __ATOMIC_RELAXED)) {
        return;
    }
    if (kt_take_from_away_holder() || kt_spin_for_lock()) {
        return;
    }
    if (state != 2) {
        state = __atomic_exchange_n(&kt_mutator_lock, 2, __ATOMIC_SEQ_CST);
    }
    bool timing = false;
    while (state != 0) {
        /* The holder may have gone away after the first look; it wakes a sleeper when it does. */
        if (kt_take_from_away_holder()) {
            break;
        }
        if (!timing) {
            uint32_t none = 0;
            timing = __atomic_compare_exchange_n(&kt_timed_waiter, &none, 1, false,
                                                 __ATOMIC_ACQ_REL, __ATOMIC_RELAXED);
        }
        kt_sys_futex_wait_micros(&kt_mutator_lock, 2,
                                 timing ? KT_SLICE_MICROS : KT_RECLAIM_MICROS);
        state = __atomic_exchange_n(&kt_mutator_lock, 2, __ATOMIC_SEQ_CST);
        if (state != 0 && timing) {
            __atomic_fetch_or(&kt_safepoint_requested, 1, __ATOMIC_RELAXED);
        }
    }
    if (timing) {
        /* Another sleeper takes over the timing: it wakes, finds the lock held and times its wait. */
        __atomic_store_n(&kt_timed_waiter, 0, __ATOMIC_RELEASE);
        kt_sys_futex_wake(&kt_mutator_lock, 1);
    }
}

/* The holder goes into foreign code: its state is recorded, and the lock stays held but may be
   taken. A sleeper is woken so that it can take it. */
static void kt_hold_away(void) {
    __atomic_store_n(&kt_holder_away, 1, __ATOMIC_SEQ_CST);
    if (__atomic_load_n(&kt_mutator_lock, __ATOMIC_SEQ_CST) == 2 &&
        __atomic_load_n(&kt_spinners, __ATOMIC_SEQ_CST) == 0) {
        kt_sys_futex_wake(&kt_mutator_lock, 1);
    }
}

/* The holder is back from foreign code: true when nobody took the lock meanwhile. */
static bool kt_hold_back(void) { return kt_take_from_away_holder(); }

static void kt_unlock(void) {
    if (__atomic_fetch_sub(&kt_mutator_lock, 1, __ATOMIC_RELEASE) != 1) {
        __atomic_store_n(&kt_mutator_lock, 0, __ATOMIC_RELEASE);
        kt_sys_futex_wake(&kt_mutator_lock, 1);
    }
}

#define kt_current_thread_id kt_sys_gettid

#endif

/* ---- the registry ------------------------------------------------------------------------------

   Every attached thread, changed only by the holder. */

static KThread *kt_threads;
bool kt_multi;
/* `-Xnative-parallel`: set once at program start, before a second thread exists. Nothing reads it
   yet; the pieces that run threads in parallel read it. */
bool kt_parallel;
void kt_runtime_parallel(void) { kt_parallel = true; }

void kt_threads_forget_leases(void) {
    for (KThread *thread = kt_threads; thread != NULL; thread = thread->next) {
        for (uint32_t i = 0; i < KT_ALLOC_CLASSES; i++) {
            thread->alloc_lease[i] = NULL;
        }
    }
}


/* Raw mapped storage: stable slot addresses, owned and traced with one OS-thread lifetime. */
typedef struct KThreadObjectSlot {
    const void *declaration;
    KRef value;
    uint8_t activating;
    struct KThreadObjectSlot *next;
} KThreadObjectSlot;

/* Codegen addresses the activation byte immediately after the rooted value. */
_Static_assert(offsetof(KThreadObjectSlot, activating) - offsetof(KThreadObjectSlot, value) == 8,
               "thread object activation byte moved");

/* The holder, or NULL while every attached thread is in foreign code. Read by the release path in
   assembly, which is why it has external linkage. */
KThread *kt_running;

/* A record lives in its own mapping: a thread can be detached while others run, and the heap is for
   Kotlin values, not for the runtime's bookkeeping. */
static KThread *kt_thread_new(uintptr_t stack_bottom, KThreadId tid) {
    KThread *thread = (KThread *)kt_map(sizeof(KThread));
    thread->stack_bottom = stack_bottom;
    thread->tid = tid;
    if (kt_threads != NULL) {
        kt_multi = true;
    }
    thread->next = kt_threads;
    kt_threads = thread;
    return thread;
}

static void kt_thread_remove(KThread *thread) {
    KThread **link = &kt_threads;
    while (*link != thread) {
        link = &(*link)->next;
    }
    *link = thread->next;
    kt_workers_thread_ended(thread);
    kt_gc_release_leases(thread);
    KThreadObjectSlot *slot = thread->object_slots;
    while (slot != NULL) {
        KThreadObjectSlot *next = slot->next;
        kt_unmap(slot, sizeof(KThreadObjectSlot));
        slot = next;
    }
    kt_unmap(thread, sizeof(KThread));
}

/* A thread's number in its name, `Thread-<n>`: the threads the runtime starts and those foreign code
   attaches are numbered from 0 in the order they appear, as the JVM numbers unnamed threads. The
   program's first thread is `main`. */
#define KT_MAIN_THREAD UINT32_MAX
static uint32_t kt_numbered_threads;

/* Write `thread`'s name into `name`, which holds at least 20 bytes, and answer its length. */
static size_t kt_thread_name(const KThread *thread, char *name) {
    if (thread->number == KT_MAIN_THREAD) {
        memcpy(name, "main", 4);
        return 4;
    }
    memcpy(name, "Thread-", 7);
    size_t length = 7;
    char digits[10];
    size_t count = 0;
    uint32_t number = thread->number;
    do {
        digits[count++] = (char)('0' + number % 10);
        number /= 10;
    } while (number != 0);
    while (count > 0) {
        name[length++] = digits[--count];
    }
    return length;
}

size_t kt_current_thread_name(char *name) { return kt_thread_name(kt_running, name); }

/* End the process on the exception `thread` left in flight, if it left one, reported on the
   thread's name as Kotlin reports an exception nothing caught. The caller holds the lock. */
static void kt_end_on_uncaught(const KThread *thread) {
    char name[20];
    size_t length = kt_thread_name(thread, name);
    kt_report_uncaught(name, length);
}

static KThread *kt_thread_of(KThreadId tid) {
    for (KThread *thread = kt_threads; thread != NULL; thread = thread->next) {
        if (thread->tid == tid) {
            return thread;
        }
    }
    return NULL;
}

/* A host supplies the OS-thread lifetime; callbacks still supply each temporary stack boundary. */
KThread *kt_thread_lifetime_begin(void) {
    KThreadId tid = kt_current_thread_id();
    kt_lock();
    if (kt_thread_of(tid) != NULL) {
        KT_FAIL("krusty: the OS thread already has a runtime lifetime\n");
    }
    KThread *thread = kt_thread_new(0, tid);
    thread->number = kt_numbered_threads++;
    thread->persistent = true;
    thread->dormant = true;
    thread->released = true;
    kt_unlock();
    return thread;
}

void kt_thread_lifetime_end(KThread *thread) {
    KThreadId tid = kt_current_thread_id();
    kt_lock();
    /* Authenticate the current owner before dereferencing its token. A host balances one begin
       and end on the same OS thread; a token is invalid after its end. */
    if (kt_thread_of(tid) != thread || thread == NULL || !thread->persistent ||
        !thread->dormant) {
        KT_FAIL("krusty: ending a thread lifetime outside its inactive owner\n");
    }
    kt_thread_remove(thread);
    kt_unlock();
}

KRef *kt_thread_object_slot(const void *canonical_declaration_token) {
    KThread *thread = kt_running;
    if (thread == NULL || thread->tid != kt_current_thread_id() || !thread->persistent ||
        canonical_declaration_token == NULL) {
        KT_FAIL("krusty: object slots require an active registered OS-thread lifetime\n");
    }
    for (KThreadObjectSlot *slot = thread->object_slots; slot != NULL; slot = slot->next) {
        if (slot->declaration == canonical_declaration_token) {
            return &slot->value;
        }
    }
    KThreadObjectSlot *slot = (KThreadObjectSlot *)kt_map(sizeof(KThreadObjectSlot));
    slot->declaration = canonical_declaration_token;
    slot->next = thread->object_slots;
    thread->object_slots = slot;
    return &slot->value;
}

/* Become the holder: take the lock and the thread's own exception slot. */
static void kt_acquire(KThread *thread) {
    kt_lock();
    kt_running = thread;
    thread->released = false;
    /* Where each thread has its own slot it was never given up, and the record's copy is only
       what the collector read. */
    if (!kt_parallel) {
        KT_PENDING = thread->pending;
    }
    thread->pending = NULL;
}

/* Stop being the holder. The thread's registers and stack pointer are already recorded. */
static void kt_release(KThread *thread) {
    thread->pending = KT_PENDING;
    if (!kt_parallel) {
        KT_PENDING = NULL;
    }
    thread->released = true;
    kt_running = NULL;
    kt_unlock();
}

/* A thread inside an initializer that publishes state before it has built it (a singleton's slot, a
   file's flag, a class's statics, an enum's entries) must not hand the lock to another thread by
   yielding at a poll, which could read the half-built state: `kt_safepoint_yield` returns at once
   while the depth is not zero. A foreign call in the initializer does release the lock, as it must
   when the call waits for another thread, and then every other thread that reaches a read of that
   initializer's state waits for it (`kt_initializer_wait`), as in Kotlin/Native, where only the
   threads that touch the same singleton wait. The initializer is named by the address of the slot or
   flag its state lives in. */
uint32_t kt_blocked_inits;
static uint32_t kt_init_epoch;
static uint32_t kt_init_waiters;

void kt_initializer_enter(uintptr_t key, KInitRecord *record) {
    KThread *thread = kt_running;
    record->key = key;
    record->outer = thread->init_top;
    thread->init_top = record;
    thread->initializer_depth++;
}

void kt_initializer_leave(void) {
    KThread *thread = kt_running;
    thread->init_top = thread->init_top->outer;
    thread->initializer_depth--;
    if (__atomic_load_n(&kt_init_waiters, __ATOMIC_SEQ_CST) != 0) {
        __atomic_add_fetch(&kt_init_epoch, 1, __ATOMIC_SEQ_CST);
        kt_sys_futex_wake(&kt_init_epoch, 0x7fffffff);
    }
}

/* Whether the thread is inside the initializer `key` names. */
static bool kt_inside_initializer(const KThread *thread, uintptr_t key) {
    for (const KInitRecord *record = thread->init_top; record != NULL; record = record->outer) {
        if (record->key == key) {
            return true;
        }
    }
    return false;
}

/* A read of the state of the initializer `key` names, made while some thread is away from an
   initializer: wait until no other thread is inside that one. The thread that is inside it reads
   its own half-built state, as a recursive read does. Another thread's initializer is complete when
   it leaves, which is what the wait is for. Answers whether it waited, so that the reader reads the
   state again: the initializer may have failed. */
int32_t kt_initializer_wait(uintptr_t key) {
    KThread *self = kt_running;
    if (kt_inside_initializer(self, key)) {
        return 0;
    }
    int32_t waited = 0;
    for (;;) {
        bool inside = false;
        for (KThread *thread = kt_threads; thread != NULL; thread = thread->next) {
            if (thread != self && kt_inside_initializer(thread, key)) {
                inside = true;
                break;
            }
        }
        if (!inside) {
            return waited;
        }
        waited = 1;
        uint32_t seen = __atomic_load_n(&kt_init_epoch, __ATOMIC_SEQ_CST);
        __atomic_add_fetch(&kt_init_waiters, 1, __ATOMIC_SEQ_CST);
        KThread *released = kt_native_enter();
        kt_sys_futex_wait_micros(&kt_init_epoch, seen, -1);
        kt_native_leave(released);
        __atomic_sub_fetch(&kt_init_waiters, 1, __ATOMIC_SEQ_CST);
    }
}

/* ---- giving the lock to a waiting thread ----------------------------------------------------
   Called from the safepoint stubs below, which have pushed every register the compiled code could
   hold a reference in onto the stack, so `sp` (the lowest of those pushes) bounds the thread's roots
   exactly as the registers `kt_native_enter` records do. The thread leaves the way it does for a
   foreign call and takes the lock back after the waiter has had a chance to get it: the lock is not
   fair, and without the pause the thread would often win it again before the waiter ran. */
#if defined(__linux__)
static void kt_window_park_at(KThread *thread, uintptr_t sp);
extern uint32_t kt_world_stopping;

void kt_safepoint_yield(uintptr_t sp) {
    /* Compiled code that runs in an unlocked window polls the same word, and what it is asked to
       do there is stop for a collection, not hand the lock over: the thread's own record says
       which state it is in. */
    KThread *own = kt_os_thread_record();
    if (own != NULL && own->released) {
        if (__atomic_load_n(&kt_world_stopping, __ATOMIC_SEQ_CST) != 0) {
            kt_window_park_at(own, sp);
        }
        return;
    }
    KThread *thread = kt_running;
    __atomic_fetch_and(&kt_safepoint_requested, ~(uint64_t)1, __ATOMIC_RELAXED);
    if (thread->initializer_depth != 0) {
        return;
    }
    thread->saved_sp = sp;
    kt_release(thread);
    /* Sleeps only while the lock is still free, and for no longer than a waiter needs to wake. */
    kt_sys_futex_wait_micros(&kt_mutator_lock, 0, KT_HANDOFF_MICROS);
    kt_acquire(thread);
}
#endif

#if defined(__linux__) && defined(__x86_64__)
/* `kt_safepoint_slow_preserved` is called by compiled code with Cranelift's `preserve_all` calling
   convention: it must return with every register but the stack pointer as it found it. */
__asm__(".text\n"
        ".globl kt_safepoint_slow_preserved\n"
        ".type kt_safepoint_slow_preserved, @function\n"
        "kt_safepoint_slow_preserved:\n"
        "  pushq %rax\n  pushq %rcx\n  pushq %rdx\n  pushq %rsi\n  pushq %rdi\n"
        "  pushq %r8\n  pushq %r9\n  pushq %r10\n  pushq %r11\n"
        "  pushq %rbx\n  pushq %rbp\n  pushq %r12\n  pushq %r13\n  pushq %r14\n  pushq %r15\n"
        "  subq $256, %rsp\n"
        "  movdqu %xmm0, 0(%rsp)\n   movdqu %xmm1, 16(%rsp)\n   movdqu %xmm2, 32(%rsp)\n"
        "  movdqu %xmm3, 48(%rsp)\n  movdqu %xmm4, 64(%rsp)\n   movdqu %xmm5, 80(%rsp)\n"
        "  movdqu %xmm6, 96(%rsp)\n  movdqu %xmm7, 112(%rsp)\n  movdqu %xmm8, 128(%rsp)\n"
        "  movdqu %xmm9, 144(%rsp)\n movdqu %xmm10, 160(%rsp)\n movdqu %xmm11, 176(%rsp)\n"
        "  movdqu %xmm12, 192(%rsp)\n movdqu %xmm13, 208(%rsp)\n movdqu %xmm14, 224(%rsp)\n"
        "  movdqu %xmm15, 240(%rsp)\n"
        "  movq %rsp, %rdi\n"
        "  call kt_safepoint_yield\n"
        "  movdqu 0(%rsp), %xmm0\n   movdqu 16(%rsp), %xmm1\n   movdqu 32(%rsp), %xmm2\n"
        "  movdqu 48(%rsp), %xmm3\n  movdqu 64(%rsp), %xmm4\n   movdqu 80(%rsp), %xmm5\n"
        "  movdqu 96(%rsp), %xmm6\n  movdqu 112(%rsp), %xmm7\n  movdqu 128(%rsp), %xmm8\n"
        "  movdqu 144(%rsp), %xmm9\n movdqu 160(%rsp), %xmm10\n movdqu 176(%rsp), %xmm11\n"
        "  movdqu 192(%rsp), %xmm12\n movdqu 208(%rsp), %xmm13\n movdqu 224(%rsp), %xmm14\n"
        "  movdqu 240(%rsp), %xmm15\n"
        "  addq $256, %rsp\n"
        "  popq %r15\n  popq %r14\n  popq %r13\n  popq %r12\n  popq %rbp\n  popq %rbx\n"
        "  popq %r11\n  popq %r10\n  popq %r9\n  popq %r8\n"
        "  popq %rdi\n  popq %rsi\n  popq %rdx\n  popq %rcx\n  popq %rax\n"
        "  ret\n"
        ".size kt_safepoint_slow_preserved, .-kt_safepoint_slow_preserved\n");
#elif defined(__linux__) && defined(__aarch64__)
__asm__(".text\n"
        ".globl kt_safepoint_slow_preserved\n"
        ".type kt_safepoint_slow_preserved, %function\n"
        "kt_safepoint_slow_preserved:\n"
        "  sub sp, sp, #768\n"
        "  stp x0, x1, [sp, #0]\n    stp x2, x3, [sp, #16]\n   stp x4, x5, [sp, #32]\n"
        "  stp x6, x7, [sp, #48]\n   stp x8, x9, [sp, #64]\n   stp x10, x11, [sp, #80]\n"
        "  stp x12, x13, [sp, #96]\n stp x14, x15, [sp, #112]\n stp x16, x17, [sp, #128]\n"
        "  stp x18, x19, [sp, #144]\n stp x20, x21, [sp, #160]\n stp x22, x23, [sp, #176]\n"
        "  stp x24, x25, [sp, #192]\n stp x26, x27, [sp, #208]\n stp x28, x29, [sp, #224]\n"
        "  str x30, [sp, #240]\n"
        "  stp q0, q1, [sp, #256]\n   stp q2, q3, [sp, #288]\n   stp q4, q5, [sp, #320]\n"
        "  stp q6, q7, [sp, #352]\n   stp q8, q9, [sp, #384]\n   stp q10, q11, [sp, #416]\n"
        "  stp q12, q13, [sp, #448]\n stp q14, q15, [sp, #480]\n stp q16, q17, [sp, #512]\n"
        "  stp q18, q19, [sp, #544]\n stp q20, q21, [sp, #576]\n stp q22, q23, [sp, #608]\n"
        "  stp q24, q25, [sp, #640]\n stp q26, q27, [sp, #672]\n stp q28, q29, [sp, #704]\n"
        "  stp q30, q31, [sp, #736]\n"
        "  mov x0, sp\n"
        "  bl kt_safepoint_yield\n"
        "  ldp q30, q31, [sp, #736]\n ldp q28, q29, [sp, #704]\n ldp q26, q27, [sp, #672]\n"
        "  ldp q24, q25, [sp, #640]\n ldp q22, q23, [sp, #608]\n ldp q20, q21, [sp, #576]\n"
        "  ldp q18, q19, [sp, #544]\n ldp q16, q17, [sp, #512]\n ldp q14, q15, [sp, #480]\n"
        "  ldp q12, q13, [sp, #448]\n ldp q10, q11, [sp, #416]\n ldp q8, q9, [sp, #384]\n"
        "  ldp q6, q7, [sp, #352]\n   ldp q4, q5, [sp, #320]\n   ldp q2, q3, [sp, #288]\n"
        "  ldp q0, q1, [sp, #256]\n"
        "  ldr x30, [sp, #240]\n"
        "  ldp x28, x29, [sp, #224]\n ldp x26, x27, [sp, #208]\n ldp x24, x25, [sp, #192]\n"
        "  ldp x22, x23, [sp, #176]\n ldp x20, x21, [sp, #160]\n ldp x18, x19, [sp, #144]\n"
        "  ldp x16, x17, [sp, #128]\n ldp x14, x15, [sp, #112]\n ldp x12, x13, [sp, #96]\n"
        "  ldp x10, x11, [sp, #80]\n  ldp x8, x9, [sp, #64]\n    ldp x6, x7, [sp, #48]\n"
        "  ldp x4, x5, [sp, #32]\n    ldp x2, x3, [sp, #16]\n    ldp x0, x1, [sp, #0]\n"
        "  add sp, sp, #768\n"
        "  ret\n"
        ".size kt_safepoint_slow_preserved, .-kt_safepoint_slow_preserved\n");
#elif defined(__linux__) && defined(__riscv) && __riscv_xlen == 64
/* riscv64 has no `preserve_all` in Cranelift: compiled code calls this as an ordinary function, so
   the caller already keeps what it needs across the call. Only the registers a callee must keep (and
   so may hold a reference the collector must see) are pushed. */
__asm__(".text\n"
        ".globl kt_safepoint_slow\n"
        ".type kt_safepoint_slow, @function\n"
        "kt_safepoint_slow:\n"
        "  addi sp, sp, -112\n"
        "  sd ra, 0(sp)\n   sd s0, 8(sp)\n   sd s1, 16(sp)\n  sd s2, 24(sp)\n  sd s3, 32(sp)\n"
        "  sd s4, 40(sp)\n  sd s5, 48(sp)\n  sd s6, 56(sp)\n  sd s7, 64(sp)\n  sd s8, 72(sp)\n"
        "  sd s9, 80(sp)\n  sd s10, 88(sp)\n sd s11, 96(sp)\n"
        "  mv a0, sp\n"
        "  call kt_safepoint_yield\n"
        "  ld ra, 0(sp)\n   ld s0, 8(sp)\n   ld s1, 16(sp)\n  ld s2, 24(sp)\n  ld s3, 32(sp)\n"
        "  ld s4, 40(sp)\n  ld s5, 48(sp)\n  ld s6, 56(sp)\n  ld s7, 64(sp)\n  ld s8, 72(sp)\n"
        "  ld s9, 80(sp)\n  ld s10, 88(sp)\n ld s11, 96(sp)\n"
        "  addi sp, sp, 112\n"
        "  ret\n"
        ".size kt_safepoint_slow, .-kt_safepoint_slow\n");
#endif

/* The same for a loop that runs in an unlocked window: the thread record arrives in the first
   argument register and goes on to `kt_window_poll_slow` with the stack pointer. riscv64 compiled
   code calls `kt_window_poll` as an ordinary function. */
#if defined(__linux__) && defined(__x86_64__)
/* `kt_window_poll_preserved` is called by compiled code with Cranelift's `preserve_all` calling
   convention: it must return with every register but the stack pointer as it found it. */
__asm__(".text\n"
        ".globl kt_window_poll_preserved\n"
        ".type kt_window_poll_preserved, @function\n"
        "kt_window_poll_preserved:\n"
        "  pushq %rax\n  pushq %rcx\n  pushq %rdx\n  pushq %rsi\n  pushq %rdi\n"
        "  pushq %r8\n  pushq %r9\n  pushq %r10\n  pushq %r11\n"
        "  pushq %rbx\n  pushq %rbp\n  pushq %r12\n  pushq %r13\n  pushq %r14\n  pushq %r15\n"
        "  subq $256, %rsp\n"
        "  movdqu %xmm0, 0(%rsp)\n   movdqu %xmm1, 16(%rsp)\n   movdqu %xmm2, 32(%rsp)\n"
        "  movdqu %xmm3, 48(%rsp)\n  movdqu %xmm4, 64(%rsp)\n   movdqu %xmm5, 80(%rsp)\n"
        "  movdqu %xmm6, 96(%rsp)\n  movdqu %xmm7, 112(%rsp)\n  movdqu %xmm8, 128(%rsp)\n"
        "  movdqu %xmm9, 144(%rsp)\n movdqu %xmm10, 160(%rsp)\n movdqu %xmm11, 176(%rsp)\n"
        "  movdqu %xmm12, 192(%rsp)\n movdqu %xmm13, 208(%rsp)\n movdqu %xmm14, 224(%rsp)\n"
        "  movdqu %xmm15, 240(%rsp)\n"
        "  movq %rdi, %rsi\n  movq %rsp, %rdi\n"
        "  call kt_window_poll_slow\n"
        "  movdqu 0(%rsp), %xmm0\n   movdqu 16(%rsp), %xmm1\n   movdqu 32(%rsp), %xmm2\n"
        "  movdqu 48(%rsp), %xmm3\n  movdqu 64(%rsp), %xmm4\n   movdqu 80(%rsp), %xmm5\n"
        "  movdqu 96(%rsp), %xmm6\n  movdqu 112(%rsp), %xmm7\n  movdqu 128(%rsp), %xmm8\n"
        "  movdqu 144(%rsp), %xmm9\n movdqu 160(%rsp), %xmm10\n movdqu 176(%rsp), %xmm11\n"
        "  movdqu 192(%rsp), %xmm12\n movdqu 208(%rsp), %xmm13\n movdqu 224(%rsp), %xmm14\n"
        "  movdqu 240(%rsp), %xmm15\n"
        "  addq $256, %rsp\n"
        "  popq %r15\n  popq %r14\n  popq %r13\n  popq %r12\n  popq %rbp\n  popq %rbx\n"
        "  popq %r11\n  popq %r10\n  popq %r9\n  popq %r8\n"
        "  popq %rdi\n  popq %rsi\n  popq %rdx\n  popq %rcx\n  popq %rax\n"
        "  ret\n"
        ".size kt_window_poll_preserved, .-kt_window_poll_preserved\n");
#elif defined(__linux__) && defined(__aarch64__)
__asm__(".text\n"
        ".globl kt_window_poll_preserved\n"
        ".type kt_window_poll_preserved, %function\n"
        "kt_window_poll_preserved:\n"
        "  sub sp, sp, #768\n"
        "  stp x0, x1, [sp, #0]\n    stp x2, x3, [sp, #16]\n   stp x4, x5, [sp, #32]\n"
        "  stp x6, x7, [sp, #48]\n   stp x8, x9, [sp, #64]\n   stp x10, x11, [sp, #80]\n"
        "  stp x12, x13, [sp, #96]\n stp x14, x15, [sp, #112]\n stp x16, x17, [sp, #128]\n"
        "  stp x18, x19, [sp, #144]\n stp x20, x21, [sp, #160]\n stp x22, x23, [sp, #176]\n"
        "  stp x24, x25, [sp, #192]\n stp x26, x27, [sp, #208]\n stp x28, x29, [sp, #224]\n"
        "  str x30, [sp, #240]\n"
        "  stp q0, q1, [sp, #256]\n   stp q2, q3, [sp, #288]\n   stp q4, q5, [sp, #320]\n"
        "  stp q6, q7, [sp, #352]\n   stp q8, q9, [sp, #384]\n   stp q10, q11, [sp, #416]\n"
        "  stp q12, q13, [sp, #448]\n stp q14, q15, [sp, #480]\n stp q16, q17, [sp, #512]\n"
        "  stp q18, q19, [sp, #544]\n stp q20, q21, [sp, #576]\n stp q22, q23, [sp, #608]\n"
        "  stp q24, q25, [sp, #640]\n stp q26, q27, [sp, #672]\n stp q28, q29, [sp, #704]\n"
        "  stp q30, q31, [sp, #736]\n"
        "  mov x1, x0\n  mov x0, sp\n"
        "  bl kt_window_poll_slow\n"
        "  ldp q30, q31, [sp, #736]\n ldp q28, q29, [sp, #704]\n ldp q26, q27, [sp, #672]\n"
        "  ldp q24, q25, [sp, #640]\n ldp q22, q23, [sp, #608]\n ldp q20, q21, [sp, #576]\n"
        "  ldp q18, q19, [sp, #544]\n ldp q16, q17, [sp, #512]\n ldp q14, q15, [sp, #480]\n"
        "  ldp q12, q13, [sp, #448]\n ldp q10, q11, [sp, #416]\n ldp q8, q9, [sp, #384]\n"
        "  ldp q6, q7, [sp, #352]\n   ldp q4, q5, [sp, #320]\n   ldp q2, q3, [sp, #288]\n"
        "  ldp q0, q1, [sp, #256]\n"
        "  ldr x30, [sp, #240]\n"
        "  ldp x28, x29, [sp, #224]\n ldp x26, x27, [sp, #208]\n ldp x24, x25, [sp, #192]\n"
        "  ldp x22, x23, [sp, #176]\n ldp x20, x21, [sp, #160]\n ldp x18, x19, [sp, #144]\n"
        "  ldp x16, x17, [sp, #128]\n ldp x14, x15, [sp, #112]\n ldp x12, x13, [sp, #96]\n"
        "  ldp x10, x11, [sp, #80]\n  ldp x8, x9, [sp, #64]\n    ldp x6, x7, [sp, #48]\n"
        "  ldp x4, x5, [sp, #32]\n    ldp x2, x3, [sp, #16]\n    ldp x0, x1, [sp, #0]\n"
        "  add sp, sp, #768\n"
        "  ret\n"
        ".size kt_window_poll_preserved, .-kt_window_poll_preserved\n");
#endif

void kt_runtime_init(void *stack_bottom) {
    /* The thread that starts the program is the first attached thread, and the holder from here on.
       A second call (a driver that initializes twice) only moves its bottom. */
    if (kt_running != NULL) {
        kt_running->stack_bottom = (uintptr_t)stack_bottom;
        return;
    }
    kt_box_caches_fill();
    kt_lock();
    kt_running = kt_thread_new((uintptr_t)stack_bottom, kt_current_thread_id());
    kt_running->number = KT_MAIN_THREAD;
    kt_running->persistent = true;
    kt_os_thread_bind(kt_running);
}

/* ---- out to foreign code -----------------------------------------------------------------------

   `kt_native_enter` must record the callee-saved registers EXACTLY as its caller left them: a
   reference whose only copy is in one of them belongs to a Kotlin frame that is waiting for the
   foreign call to return, and the foreign code may keep it in that register for as long as it
   runs. A C function cannot promise that — its own prologue may already have reused a register
   before any statement runs — so the entry is assembly, which stores the registers into the
   holder's record, stores the stack pointer, and tail-calls the C half. Its offsets are the
   record's, asserted below. */

_Static_assert(offsetof(KThread, registers) == 0, "kt_native_enter stores registers at offset 0");
_Static_assert(offsetof(KThread, saved_sp) == 8 * KT_SAVED_REGISTERS,
               "kt_native_enter stores the stack pointer after the registers");

#if defined(__linux__)
KThread *kt_native_release(void);

#if defined(__x86_64__)
__asm__(".text\n"
        ".globl kt_native_enter\n"
        ".type kt_native_enter, @function\n"
        "kt_native_enter:\n"
        "  movq kt_running(%rip), %rax\n"
        "  movq %rbx, 0(%rax)\n"
        "  movq %rbp, 8(%rax)\n"
        "  movq %r12, 16(%rax)\n"
        "  movq %r13, 24(%rax)\n"
        "  movq %r14, 32(%rax)\n"
        "  movq %r15, 40(%rax)\n"
        "  movq %rsp, 96(%rax)\n"
        "  jmp kt_native_release\n"
        ".size kt_native_enter, .-kt_native_enter\n");
#elif defined(__aarch64__)
__asm__(".text\n"
        ".globl kt_native_enter\n"
        ".type kt_native_enter, %function\n"
        "kt_native_enter:\n"
        "  adrp x9, kt_running\n"
        "  ldr x9, [x9, :lo12:kt_running]\n"
        "  stp x19, x20, [x9, #0]\n"
        "  stp x21, x22, [x9, #16]\n"
        "  stp x23, x24, [x9, #32]\n"
        "  stp x25, x26, [x9, #48]\n"
        "  stp x27, x28, [x9, #64]\n"
        "  str x29, [x9, #80]\n"
        "  mov x10, sp\n"
        "  str x10, [x9, #96]\n"
        "  b kt_native_release\n"
        ".size kt_native_enter, .-kt_native_enter\n");
#elif defined(__riscv) && __riscv_xlen == 64
__asm__(".text\n"
        ".globl kt_native_enter\n"
        ".type kt_native_enter, @function\n"
        "kt_native_enter:\n"
        "  lla t0, kt_running\n"
        "  ld t0, 0(t0)\n"
        "  sd s0, 0(t0)\n"
        "  sd s1, 8(t0)\n"
        "  sd s2, 16(t0)\n"
        "  sd s3, 24(t0)\n"
        "  sd s4, 32(t0)\n"
        "  sd s5, 40(t0)\n"
        "  sd s6, 48(t0)\n"
        "  sd s7, 56(t0)\n"
        "  sd s8, 64(t0)\n"
        "  sd s9, 72(t0)\n"
        "  sd s10, 80(t0)\n"
        "  sd s11, 88(t0)\n"
        "  sd sp, 96(t0)\n"
        "  tail kt_native_release\n"
        ".size kt_native_enter, .-kt_native_enter\n");
#else
#error "krusty native: unsupported architecture"
#endif

#endif

/* The C half of `kt_native_enter`, entered by a tail call with the caller's return address still in
   place, so its return is the entry's. The stack pointer the entry recorded is the caller's at the
   call: every Kotlin frame of this thread lies at or above it. */
KThread *kt_native_release(void) {
    KThread *thread = kt_running;
    if (thread->initializer_depth != 0) {
        thread->init_blocked++;
        __atomic_add_fetch(&kt_blocked_inits, 1, __ATOMIC_SEQ_CST);
    }
#if defined(__linux__)
    thread->pending = KT_PENDING;
    KT_PENDING = NULL;
    thread->released = true;
    kt_running = NULL;
    kt_hold_away();
#else
    kt_release(thread);
#endif
    return thread;
}

void kt_native_leave(KThread *thread) {
    bool held = false;
#if defined(__linux__)
    if (kt_hold_back()) {
        kt_running = thread;
        thread->released = false;
        KT_PENDING = thread->pending;
        thread->pending = NULL;
        held = true;
    }
#endif
    if (!held) {
        kt_acquire(thread);
    }
    /* Counted until the thread holds the lock again: until then a thread that reads what its
       initializer built so far must still wait for it. */
    if (thread->init_blocked != 0) {
        thread->init_blocked--;
        __atomic_sub_fetch(&kt_blocked_inits, 1, __ATOMIC_SEQ_CST);
    }
}

/* ---- unlocked windows ----------------------------------------------------------------------------
   See "unlocked windows" in krusty_internal.h. `kt_open_windows` counts the threads running without
   the lock; the collector, which holds the lock, so that no thread can open one, sets
   `kt_world_stopping` and sleeps on the count until it reaches zero. A thread in a window reads the
   flag at each poll. */
#if defined(__linux__)
uint32_t kt_open_windows;
uint32_t kt_world_stopping;

KThread *kt_window_open(void) {
    KThread *thread = kt_running;
    if (thread->initializer_depth != 0) {
        /* The same account a foreign call inside an initializer keeps: compiled reads of
           initializer state wait for the initializer while this thread is away from it. */
        thread->init_blocked++;
        __atomic_add_fetch(&kt_blocked_inits, 1, __ATOMIC_SEQ_CST);
    }
    __atomic_add_fetch(&kt_open_windows, 1, __ATOMIC_SEQ_CST);
    /* The record holds a copy so that the collector sees the exception. Where it is the thread's
       own slot it stays in place: compiled code that opens the window again after a call that
       raised still has to find it there. */
    thread->pending = KT_PENDING;
    if (!kt_parallel) {
        KT_PENDING = NULL;
    }
    thread->released = true;
    kt_running = NULL;
    kt_unlock();
    return thread;
}

/* The window ends for the collector: every open window is counted, so a count that reaches zero is
   a world every thread of which has recorded its stack. */
static void kt_window_end_count(void) {
    if (__atomic_sub_fetch(&kt_open_windows, 1, __ATOMIC_SEQ_CST) == 0) {
        kt_sys_futex_wake(&kt_open_windows, 1);
    }
}

/* Record where this thread's frames end and leave the window, wait for the collection that asked,
   and come back. `__builtin_unwind_init` in the caller has spilled the callee-saved registers into
   that caller's frame, which lies above the marker below, so the range from the marker covers them. */
static void kt_window_park_at(KThread *thread, uintptr_t sp) {
    thread->saved_sp = sp;
    /* An exception in flight is a root, and the collector reads it from the record. */
    thread->pending = KT_PENDING;
    kt_window_end_count();
    kt_lock();
    __atomic_add_fetch(&kt_open_windows, 1, __ATOMIC_SEQ_CST);
    kt_unlock();
}

__attribute__((noinline)) static void kt_window_park(KThread *thread) {
    volatile uintptr_t marker = 0;
    kt_window_park_at(thread, (uintptr_t)&marker);
}

/* The slow path of a compiled loop's poll: `sp` is the stack pointer under the registers a stub
   spilled, so the range from it holds every reference the loop kept. */
void kt_window_poll_slow(uintptr_t sp, KThread *thread) {
    if (__atomic_load_n(&kt_world_stopping, __ATOMIC_SEQ_CST) != 0) {
        kt_window_park_at(thread, sp);
    }
}

__attribute__((noinline, disable_tail_calls)) void kt_window_poll(KThread *thread) {
    __builtin_unwind_init();
    if (__atomic_load_n(&kt_world_stopping, __ATOMIC_SEQ_CST) != 0) {
        kt_window_park(thread);
    }
}

__attribute__((noinline)) static void kt_window_leave(KThread *thread) {
    volatile uintptr_t marker = 0;
    thread->saved_sp = (uintptr_t)&marker;
    kt_window_end_count();
    kt_acquire(thread);
    kt_gc_count_allocated(thread->window_bytes);
    thread->window_bytes = 0;
    if (thread->init_blocked != 0) {
        thread->init_blocked--;
        __atomic_sub_fetch(&kt_blocked_inits, 1, __ATOMIC_SEQ_CST);
    }
}

__attribute__((noinline, disable_tail_calls)) void kt_window_close(KThread *thread) {
    __builtin_unwind_init();
    kt_window_leave(thread);
}

/* A job a worker thread runs is compiled code that polls and takes the lock around every runtime
   call that needs it, so it runs in a window from the start: the thread holds the lock only where
   the runtime needs it. Only under `-Xnative-parallel`, whose programs bracket those calls. */
/* A loop's window: opened unless the thread is already in one (a job's, or an enclosing loop's),
   in which case it answers NULL and the loop leaves the thread as it is. */
KThread *kt_window_enter(void) {
    KThread *own = kt_os_thread_record();
    if (own != NULL && own->released) {
        return NULL;
    }
    return kt_window_open();
}

void kt_window_exit(KThread *opened) {
    /* A failed check or an exception path may have taken the lock back already. */
    if (opened != NULL && opened->released) {
        kt_window_close(opened);
    }
}

KThread *kt_job_window_open(void) { return kt_parallel ? kt_window_open() : NULL; }

void kt_job_window_close(KThread *window) {
    /* A call that raised stays locked, so the job may end without its window. */
    if (window != NULL && window->released) {
        kt_window_close(window);
    }
}

void kt_world_stop(void) {
    __atomic_store_n(&kt_world_stopping, 1, __ATOMIC_SEQ_CST);
    /* Compiled code in a window that polls the lock's request word sees the stop there too. */
    __atomic_fetch_or(&kt_safepoint_requested, 2, __ATOMIC_SEQ_CST);
    for (;;) {
        uint32_t open = __atomic_load_n(&kt_open_windows, __ATOMIC_SEQ_CST);
        if (open == 0) {
            return;
        }
        kt_sys_futex_wait(&kt_open_windows, open);
    }
}

void kt_world_resume(void) {
    __atomic_store_n(&kt_world_stopping, 0, __ATOMIC_SEQ_CST);
    __atomic_fetch_and(&kt_safepoint_requested, ~(uint64_t)2, __ATOMIC_SEQ_CST);
}
#else
/* No other platform runs a thread outside the lock yet, so there is no world to stop. */
void kt_world_stop(void) {}
void kt_world_resume(void) {}
#endif

/* ---- in from foreign code ----------------------------------------------------------------------- */

/* The room generated callback entries keep for the record (`THREAD_ENTRY_BYTES` in the code
   generator). */
_Static_assert(sizeof(KThreadEntry) <= 192, "a callback entry's frame room holds the record");

void kt_callback_enter(KThreadEntry *entry, void *stack_bottom) {
    KThreadId tid = kt_current_thread_id();
    kt_lock();
    KThread *thread = kt_thread_of(tid);
    entry->attached = thread == NULL;
    entry->outer_dormant = thread != NULL && thread->dormant;
    if (thread == NULL) {
        thread = kt_thread_new((uintptr_t)stack_bottom, tid);
        thread->number = kt_numbered_threads++;
    } else if (entry->outer_dormant) {
        thread->stack_bottom = (uintptr_t)stack_bottom;
        thread->dormant = false;
    } else {
        /* A callback on a thread that is in a `kt_native_enter`: its released state describes the
           Kotlin frames waiting above this one, and is put back on the way out. Until then this
           thread's frames are scanned from wherever it is, which covers those too. */
        for (unsigned i = 0; i < KT_SAVED_REGISTERS; i++) {
            entry->outer_registers[i] = thread->registers[i];
        }
        entry->outer_sp = thread->saved_sp;
        entry->outer_pending = thread->pending;
        thread->pending = NULL;
    }
    entry->thread = thread;
    kt_running = thread;
    thread->released = false;
    KT_PENDING = NULL;
}

void kt_callback_leave(KThreadEntry *entry) {
    KThread *thread = entry->thread;
    /* An exception the callback did not catch has nowhere to go: the foreign code it would return to
       knows nothing of Kotlin exceptions, and once the lock is released a heap reference handed to it
       would be held by no root while another thread collects. So it ends the process here, with the
       lock still held, as Kotlin/Native ends one that escapes a `staticCFunction`. */
    kt_end_on_uncaught(thread);
    if (entry->attached) {
        /* The thread leaves the runtime: its stack is about to be returned to whoever owns it, and
           nothing on it is a root any more. */
        kt_thread_remove(thread);
        kt_running = NULL;
        kt_unlock();
        return;
    }
    if (entry->outer_dormant) {
        /* The lifetime stays, but no frame/register from this callback remains a root. */
        thread->dormant = true;
        thread->released = true;
        thread->stack_bottom = 0;
        thread->saved_sp = 0;
        KT_PENDING = NULL;
        kt_running = NULL;
        kt_unlock();
        return;
    }
    /* Back to the foreign code that called in, and through it to the Kotlin frames that called out:
       the state recorded when they did is what describes this thread again. */
    for (unsigned i = 0; i < KT_SAVED_REGISTERS; i++) {
        thread->registers[i] = entry->outer_registers[i];
    }
    thread->saved_sp = entry->outer_sp;
    KT_PENDING = entry->outer_pending;
    kt_release(thread);
}

/* ---- threads the runtime starts ----------------------------------------------------------------

   Linux uses clone on a runtime-owned 8 MiB stack. Darwin and Windows use their platform
   thread libraries and inherit the worker stack size those libraries choose. The registry
   and the mutator lifecycle are shared. */

#if defined(__linux__)

#define KT_THREAD_STACK_BYTES ((size_t)8 * 1024 * 1024)
#define KT_GUARD_BYTES ((size_t)4096)

struct KThreadHandle {
    uint32_t exited;
    void *stack;
};

/* The routine and argument ride on the new stack, where only the child reads them. */
#if defined(__x86_64__)
/* clone(flags, stack, parent_tid, child_tid, tls): rdi, rsi, rdx, r10, r8. */
__asm__(".text\n"
        ".globl kt_clone\n"
        ".type kt_clone, @function\n"
        "kt_clone:\n"
        "  subq $16, %rsi\n"
        "  movq %rcx, 0(%rsi)\n"
        "  movq %r8, 8(%rsi)\n"
        "  movq %rdx, %r10\n"
        "  xorl %edx, %edx\n"
        "  xorl %r8d, %r8d\n"
        "  movl $56, %eax\n"
        "  syscall\n"
        "  testq %rax, %rax\n"
        "  jnz 1f\n"
        "  xorl %ebp, %ebp\n"
        "  popq %rax\n"
        "  popq %rdi\n"
        "  call *%rax\n"
        "  ud2\n"
        "1:\n"
        "  ret\n"
        ".size kt_clone, .-kt_clone\n");
#elif defined(__aarch64__)
/* clone(flags, stack, parent_tid, tls, child_tid): x0..x4. */
__asm__(".text\n"
        ".globl kt_clone\n"
        ".type kt_clone, %function\n"
        "kt_clone:\n"
        "  stp x3, x4, [x1, #-16]!\n"
        "  mov x4, x2\n"
        "  mov x2, #0\n"
        "  mov x3, #0\n"
        "  mov x8, #220\n"
        "  svc #0\n"
        "  cbnz x0, 1f\n"
        "  mov x29, #0\n"
        "  mov x30, #0\n"
        "  ldp x9, x0, [sp], #16\n"
        "  blr x9\n"
        "  brk #0\n"
        "1:\n"
        "  ret\n"
        ".size kt_clone, .-kt_clone\n");
#elif defined(__riscv) && __riscv_xlen == 64
/* clone(flags, stack, parent_tid, tls, child_tid): a0..a4. */
__asm__(".text\n"
        ".globl kt_clone\n"
        ".type kt_clone, @function\n"
        "kt_clone:\n"
        "  addi a1, a1, -16\n"
        "  sd a3, 0(a1)\n"
        "  sd a4, 8(a1)\n"
        "  mv a4, a2\n"
        "  li a2, 0\n"
        "  li a3, 0\n"
        "  li a7, 220\n"
        "  ecall\n"
        "  bnez a0, 1f\n"
        "  li s0, 0\n"
        "  li ra, 0\n"
        "  ld t0, 0(sp)\n"
        "  ld a0, 8(sp)\n"
        "  addi sp, sp, 16\n"
        "  jalr t0\n"
        "  unimp\n"
        "1:\n"
        "  ret\n"
        ".size kt_clone, .-kt_clone\n");
#else
#error "krusty native: unsupported architecture"
#endif

#endif

/* A started thread becomes the holder, runs the routine, and leaves the registry before its
   platform entry returns or exits so no collection scans a stack the joiner can free. */
#if defined(__linux__)
__attribute__((noreturn))
#endif
static void kt_thread_main(void *start) {
    KThread *thread = (KThread *)start;
    uintptr_t bottom = 0;
    kt_os_thread_begin();
    kt_lock();
    kt_running = thread;
    kt_os_thread_bind(thread);
    thread->tid = kt_current_thread_id();
    thread->stack_bottom = (uintptr_t)&bottom;
    thread->released = false;
    KT_PENDING = NULL;
    void (*routine)(KRef) = thread->start_routine;
    KRef argument = thread->start_argument;
    thread->start_argument = NULL;
    routine(argument);
    kt_end_on_uncaught(thread);
    kt_thread_remove(thread);
    kt_running = NULL;
    kt_unlock();
    kt_os_thread_end();
#if defined(__linux__)
    kt_sys_exit_thread();
#endif
}

#if defined(__linux__)
static long kt_spawn(KThreadHandle *handle, KThread *thread) {
    handle->stack = kt_map(KT_THREAD_STACK_BYTES);
    /* A guard below the stack: a thread that recurses past its stack faults on it, deterministically,
       instead of running on into whatever the kernel mapped next to it. */
    kt_protect_none(handle->stack, KT_GUARD_BYTES);
    __atomic_store_n(&handle->exited, 1, __ATOMIC_RELEASE);
    return kt_clone(KT_CLONE_THREAD_FLAGS, (char *)handle->stack + KT_THREAD_STACK_BYTES, &handle->exited,
                    kt_thread_main, thread);
}

#endif

KThreadHandle *kt_thread_start(void (*routine)(KRef), KRef argument) {
    /* The new thread is registered before it exists, released and with nothing on its stack yet,
       so a collection before it first runs keeps its argument; it waits for the lock this thread
       holds. */
    KThread *thread = kt_thread_new(0, 0);
    thread->persistent = true;
    thread->released = true;
    thread->start_routine = routine;
    thread->start_argument = argument;
    thread->number = kt_numbered_threads++;
    KThreadHandle *handle = (KThreadHandle *)kt_map(sizeof(KThreadHandle));
    if (kt_spawn(handle, thread) <= 0) {
        KT_FAIL("krusty: could not start a thread\n");
    }
    return handle;
}

void kt_thread_join(KThreadHandle *handle) {
    KThread *self = kt_native_enter();
#if defined(__linux__)
    while (__atomic_load_n(&handle->exited, __ATOMIC_ACQUIRE) != 0) {
        /* The kernel's wake when a thread ends is a shared futex wake. */
        kt_sys_futex_wait_shared(&handle->exited, 1);
    }
    kt_native_leave(self);
    kt_unmap(handle->stack, KT_THREAD_STACK_BYTES);
#else
    kt_wait_for_thread(handle);
    kt_native_leave(self);
#endif
    kt_unmap(handle, sizeof(KThreadHandle));
}

/* ---- roots -------------------------------------------------------------------------------------- */

uintptr_t kt_threads_running_bottom(void) {
    return kt_running == NULL ? 0 : kt_running->stack_bottom;
}

void kt_threads_scan_released(void) {
    for (KThread *thread = kt_threads; thread != NULL; thread = thread->next) {
        for (KThreadObjectSlot *slot = thread->object_slots; slot != NULL; slot = slot->next) {
            kt_gc_scan_word((uintptr_t)slot->value);
        }
        if (thread == kt_running || thread->dormant) {
            continue;
        }
        if (!thread->released) {
            KT_FAIL("krusty: a collection while another thread runs Kotlin\n");
        }
        for (unsigned i = 0; i < KT_SAVED_REGISTERS; i++) {
            kt_gc_scan_word(thread->registers[i]);
        }
        kt_gc_scan_word((uintptr_t)thread->pending);
        kt_gc_scan_word((uintptr_t)thread->start_argument);
        kt_gc_scan_range(thread->saved_sp, thread->stack_bottom);
    }
}
