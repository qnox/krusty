#ifndef KRUSTY_DARWIN_THREADS_H
#define KRUSTY_DARWIN_THREADS_H

/* The libSystem ABI uses an opaque pointer for pthread_t and a four-byte unfair lock. */
typedef struct KDarwinThread *KOsThread;
typedef struct { uint32_t opaque; } KMutatorLock;

extern int pthread_create(KOsThread *thread, const void *attributes,
                          void *(*routine)(void *), void *argument);
extern int pthread_join(KOsThread thread, void **result);
extern int pthread_threadid_np(KOsThread thread, uint64_t *id);
extern void os_unfair_lock_lock(KMutatorLock *lock);
extern void os_unfair_lock_unlock(KMutatorLock *lock);

static KMutatorLock kt_mutator_lock;

static void kt_lock(void) { os_unfair_lock_lock(&kt_mutator_lock); }
static void kt_unlock(void) { os_unfair_lock_unlock(&kt_mutator_lock); }

static KThreadId kt_current_thread_id(void) {
    uint64_t id;
    if (pthread_threadid_np(NULL, &id) != 0)
        KT_SYS_FAIL("krusty: could not read the current thread identity\n");
    return id;
}

struct KThreadHandle { KOsThread thread; };

static void *kt_pthread_main(void *thread) {
    kt_thread_main(thread);
    return NULL;
}

static bool kt_spawn(KThreadHandle *handle, KThread *thread) {
    return pthread_create(&handle->thread, NULL, kt_pthread_main, thread) == 0;
}

static void kt_wait_for_thread(KThreadHandle *handle) {
    if (pthread_join(handle->thread, NULL) != 0)
        KT_SYS_FAIL("krusty: could not join a thread\n");
}

#if defined(__aarch64__)
__asm__(".text\n"
        ".globl _kt_native_enter\n"
        "_kt_native_enter:\n"
        "  adrp x9, _kt_running@PAGE\n"
        "  ldr x9, [x9, _kt_running@PAGEOFF]\n"
        "  stp x19, x20, [x9, #0]\n"
        "  stp x21, x22, [x9, #16]\n"
        "  stp x23, x24, [x9, #32]\n"
        "  stp x25, x26, [x9, #48]\n"
        "  stp x27, x28, [x9, #64]\n"
        "  str x29, [x9, #80]\n"
        "  mov x10, sp\n"
        "  str x10, [x9, #96]\n"
        "  b _kt_native_release\n");
#elif defined(__x86_64__)
__asm__(".text\n"
        ".globl _kt_native_enter\n"
        "_kt_native_enter:\n"
        "  movq _kt_running(%rip), %rax\n"
        "  movq %rbx, 0(%rax)\n"
        "  movq %rbp, 8(%rax)\n"
        "  movq %r12, 16(%rax)\n"
        "  movq %r13, 24(%rax)\n"
        "  movq %r14, 32(%rax)\n"
        "  movq %r15, 40(%rax)\n"
        "  movq %rsp, 96(%rax)\n"
        "  jmp _kt_native_release\n");
#else
#error "krusty native: unsupported Darwin architecture"
#endif

#endif /* KRUSTY_DARWIN_THREADS_H */
