/* PLATFORM-SPECIFIC: Linux's seccomp filter. Reading a per-thread object's slot asks the kernel
   nothing: the lock holder is the running thread, so the runtime need not look up its own thread
   id. A filter that kills the process on `gettid` makes any such system call fail the driver. */
#include "driver_posix.h"
#include "krusty_internal.h"

#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <stdlib.h>

#if defined(__x86_64__)
#define PRCTL 157
#elif defined(__aarch64__) || (defined(__riscv) && __riscv_xlen == 64)
#define PRCTL 167
#else
#error "unsupported architecture"
#endif

static const char declaration;

void kt_program_entry(void) {
    uintptr_t bottom = 0;
    kt_runtime_init(&bottom);
    KRef *first = kt_thread_object_slot(&declaration);
    struct sock_filter program[] = {
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, KT_SYS_GETTID, 0, 1),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
    };
    struct sock_fprog filter = {.len = sizeof(program) / sizeof(program[0]), .filter = program};
    DRIVER_CHECK(kt_syscall(PRCTL, 38 /* PR_SET_NO_NEW_PRIVS */, 1, 0, 0, 0, 0) == 0,
                 "no_new_privs was refused");
    DRIVER_CHECK(kt_syscall(PRCTL, 22 /* PR_SET_SECCOMP */, 2 /* FILTER */, (long)&filter, 0, 0,
                            0) == 0,
                 "the seccomp filter was refused");
    for (int read = 0; read < 1000; read++) {
        DRIVER_CHECK(kt_thread_object_slot(&declaration) == first, "the slot moved");
    }
    driver_say("OK\n");
    exit(0);
}
