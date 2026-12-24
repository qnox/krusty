#ifndef KRUSTY_WINDOWS_THREADS_H
#define KRUSTY_WINDOWS_THREADS_H

typedef struct { void *opaque; } KMutatorLock;

__declspec(dllimport) void AcquireSRWLockExclusive(KMutatorLock *lock);
__declspec(dllimport) void ReleaseSRWLockExclusive(KMutatorLock *lock);
__declspec(dllimport) uint32_t GetCurrentThreadId(void);
__declspec(dllimport) void *CreateThread(const void *security, size_t stack_size,
                                         uint32_t (*routine)(void *), void *argument,
                                         uint32_t flags, uint32_t *id);
__declspec(dllimport) uint32_t WaitForSingleObject(void *handle, uint32_t timeout);
__declspec(dllimport) int32_t CloseHandle(void *handle);

static KMutatorLock kt_mutator_lock;

static void kt_lock(void) { AcquireSRWLockExclusive(&kt_mutator_lock); }
static void kt_unlock(void) { ReleaseSRWLockExclusive(&kt_mutator_lock); }

static KThreadId kt_current_thread_id(void) { return GetCurrentThreadId(); }

struct KThreadHandle { void *thread; };

static uint32_t kt_win32_thread_main(void *thread) {
    kt_thread_main(thread);
    return 0;
}

static bool kt_spawn(KThreadHandle *handle, KThread *thread) {
    handle->thread = CreateThread(NULL, 0, kt_win32_thread_main, thread, 0, NULL);
    return handle->thread != NULL;
}

static void kt_wait_for_thread(KThreadHandle *handle) {
    if (WaitForSingleObject(handle->thread, UINT32_MAX /* INFINITE */) != 0 /* WAIT_OBJECT_0 */)
        KT_SYS_FAIL("krusty: could not join a thread\n");
    if (!CloseHandle(handle->thread))
        KT_SYS_FAIL("krusty: could not close a thread handle\n");
}

#if defined(__x86_64__)
__asm__(".text\n"
        ".globl kt_native_enter\n"
        "kt_native_enter:\n"
        "  movq kt_running(%rip), %rax\n"
        "  movq %rbx, 0(%rax)\n"
        "  movq %rbp, 8(%rax)\n"
        "  movq %r12, 16(%rax)\n"
        "  movq %r13, 24(%rax)\n"
        "  movq %r14, 32(%rax)\n"
        "  movq %r15, 40(%rax)\n"
        "  movq %rdi, 48(%rax)\n"
        "  movq %rsi, 56(%rax)\n"
        "  movq %rsp, 96(%rax)\n"
        "  jmp kt_native_release\n");
#else
#error "krusty native: unsupported Windows architecture"
#endif

#endif /* KRUSTY_WINDOWS_THREADS_H */
