/* krusty native runtime: console and page memory, with a Linux syscall interface. */
#ifndef KRUSTY_SYS_H
#define KRUSTY_SYS_H

#include <stddef.h>
#include <stdint.h>

#if defined(__APPLE__) || defined(_WIN32)

#if defined(__APPLE__)
#include "krusty_darwin_sys.h"
#else
#include "krusty_windows_sys.h"
#endif

static inline void kt_sys_fail(const char *message, size_t length) {
    kt_sys_write(2, message, length);
    kt_sys_exit(134);
}

#define KT_SYS_FAIL(literal) kt_sys_fail(literal, sizeof(literal) - 1)

static inline void kt_fail_oom(void) { KT_SYS_FAIL("krusty: out of memory\n"); }

static inline void *kt_map(size_t bytes) {
    void *base = kt_os_map(bytes);
    if (base == NULL)
        kt_fail_oom();
    return base;
}

static inline void kt_unmap(void *address, size_t bytes) { kt_os_unmap(address, bytes); }

static inline void kt_protect_none(void *address, size_t bytes) {
    if (!kt_os_protect_none(address, bytes))
        kt_fail_oom();
}

#elif defined(__linux__)

#if defined(__x86_64__)
#define KT_SYS_READ 0
#define KT_SYS_WRITE 1
#define KT_SYS_MMAP 9
#define KT_SYS_MUNMAP 11
#define KT_SYS_MPROTECT 10
#define KT_SYS_EXIT 231 /* exit_group */
#define KT_SYS_EXIT_THREAD 60
#define KT_SYS_CLONE 56
#define KT_SYS_GETTID 186
#define KT_SYS_FUTEX 202
#define KT_SYS_CLOCK_GETTIME 228
#elif defined(__aarch64__) || (defined(__riscv) && __riscv_xlen == 64)
#define KT_SYS_READ 63
#define KT_SYS_WRITE 64
#define KT_SYS_MMAP 222
#define KT_SYS_MUNMAP 215
#define KT_SYS_MPROTECT 226
#define KT_SYS_EXIT 94 /* exit_group */
#define KT_SYS_EXIT_THREAD 93
#define KT_SYS_CLONE 220
#define KT_SYS_GETTID 178
#define KT_SYS_FUTEX 98
#define KT_SYS_CLOCK_GETTIME 113
#else
#error "krusty native: unsupported architecture"
#endif

static inline long kt_syscall(long number, long a0, long a1, long a2, long a3, long a4, long a5) {
#if defined(__x86_64__)
    /* The syscall ABI passes the fourth argument in r10, not rcx: `syscall` clobbers rcx. */
    register long r10 __asm__("r10") = a3;
    register long r8 __asm__("r8") = a4;
    register long r9 __asm__("r9") = a5;
    long result;
    __asm__ volatile("syscall"
                     : "=a"(result)
                     : "a"(number), "D"(a0), "S"(a1), "d"(a2), "r"(r10), "r"(r8), "r"(r9)
                     : "rcx", "r11", "memory");
    return result;
#elif defined(__aarch64__)
    register long x8 __asm__("x8") = number;
    register long x0 __asm__("x0") = a0;
    register long x1 __asm__("x1") = a1;
    register long x2 __asm__("x2") = a2;
    register long x3 __asm__("x3") = a3;
    register long x4 __asm__("x4") = a4;
    register long x5 __asm__("x5") = a5;
    __asm__ volatile("svc #0"
                     : "+r"(x0)
                     : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x5)
                     : "memory");
    return x0;
#else /* riscv64 */
    register long a7r __asm__("a7") = number;
    register long a0r __asm__("a0") = a0;
    register long a1r __asm__("a1") = a1;
    register long a2r __asm__("a2") = a2;
    register long a3r __asm__("a3") = a3;
    register long a4r __asm__("a4") = a4;
    register long a5r __asm__("a5") = a5;
    __asm__ volatile("ecall"
                     : "+r"(a0r)
                     : "r"(a7r), "r"(a1r), "r"(a2r), "r"(a3r), "r"(a4r), "r"(a5r)
                     : "memory");
    return a0r;
#endif
}

__attribute__((noreturn)) static inline void kt_sys_exit(long status) {
    kt_syscall(KT_SYS_EXIT, status, 0, 0, 0, 0, 0);
    __builtin_unreachable();
}

/* End the calling thread alone; `kt_sys_exit` ends the process. */
__attribute__((noreturn)) static inline void kt_sys_exit_thread(void) {
    for (;;) {
        kt_syscall(KT_SYS_EXIT_THREAD, 0, 0, 0, 0, 0, 0);
    }
}

#define KT_EINTR 4
#define KT_EAGAIN 11

/* `read(2)`: up to `length` bytes into `bytes`, answering the count, 0 at end of input, or a
   negated errno. Retrying is the caller's, since only it knows whether a short read is enough. */
static inline long kt_sys_read(long fd, char *bytes, size_t length) {
    return kt_syscall(KT_SYS_READ, fd, (long)bytes, (long)length, 0, 0, 0);
}

static inline void kt_sys_write(long fd, const char *bytes, size_t length) {
    size_t written = 0;
    while (written < length) {
        long step = kt_syscall(KT_SYS_WRITE, fd, (long)(bytes + written), (long)(length - written),
                               0, 0, 0);
        /* A short write is normal, and so are an interrupted one and a full non-blocking pipe: the
           rest of the buffer can still be written, so dropping it would lose output that the
           reader is about to accept. Every other error (a closed pipe, a bad descriptor) ends the
           write the way the JVM's `PrintStream` ends it: silently, because printing has no caller
           to report to. */
        if (step == -KT_EINTR || step == -KT_EAGAIN) {
            continue;
        }
        if (step <= 0) {
            return;
        }
        written += (size_t)step;
    }
}

/* Print `message` on stderr and exit the way a SIGABRT looks to a shell. */
static inline void kt_sys_fail(const char *message, size_t length) {
    kt_sys_write(2, message, length);
    kt_sys_exit(134);
}

#define KT_SYS_FAIL(literal) kt_sys_fail(literal, sizeof(literal) - 1)

static inline void kt_fail_oom(void) { KT_SYS_FAIL("krusty: out of memory\n"); }

/* Map `bytes` of fresh, zero-filled, readable and writable memory. Anonymous mappings are
   zero-filled by the kernel; callers rely on that instead of clearing. Exits on failure: there is
   no caller that could do anything else with a failed mapping. */
static inline void *kt_map(size_t bytes) {
    /* PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS, no file. */
    long mapped = kt_syscall(KT_SYS_MMAP, 0, (long)bytes, 3, 0x22, -1, 0);
    if (mapped <= 0 && mapped >= -4095) {
        kt_fail_oom();
    }
    return (void *)mapped;
}

static inline void kt_unmap(void *address, size_t bytes) {
    kt_syscall(KT_SYS_MUNMAP, (long)address, (long)bytes, 0, 0, 0, 0);
}

/* Make the pages over `bytes` at `address` inaccessible, so touching them faults. The length is
   rounded up to whole pages, whatever the target's page size. */
static inline void kt_protect_none(void *address, size_t bytes) {
    if (kt_syscall(KT_SYS_MPROTECT, (long)address, (long)bytes, 0 /* PROT_NONE */, 0, 0, 0) != 0) {
        kt_fail_oom();
    }
}

/* The calling thread's kernel id: how a callback from foreign code finds out which attached thread
   it is on, with no thread-local storage to ask. */
static inline long kt_sys_gettid(void) { return kt_syscall(KT_SYS_GETTID, 0, 0, 0, 0, 0, 0); }

/* Sleep while `*word` still holds `expected`, and wake one sleeper on `word`. Process-private
   futexes: the mutator lock is never shared with another process. A wait can return early, on a
   signal or a wake meant for someone else, so a caller re-checks its condition. */
#define KT_FUTEX_WAIT_PRIVATE 128
#define KT_FUTEX_WAKE_PRIVATE 129
/* FUTEX_WAIT_BITSET waits to an absolute time; with FUTEX_CLOCK_REALTIME on CLOCK_REALTIME,
   otherwise on CLOCK_MONOTONIC. */
#define KT_FUTEX_WAIT_BITSET 9
#define KT_FUTEX_PRIVATE_FLAG 128
#define KT_FUTEX_CLOCK_REALTIME 256
#define KT_FUTEX_BITSET_MATCH_ANY 0xffffffffu

static inline void kt_sys_futex_wait(uint32_t *word, uint32_t expected) {
    kt_syscall(KT_SYS_FUTEX, (long)word, KT_FUTEX_WAIT_PRIVATE, (long)expected, 0, 0, 0);
}

/* The same wait, giving up after `micros` microseconds (a negative count waits without limit).
   The kernel takes the timeout as a relative `struct timespec`, two longs. */
static inline void kt_sys_futex_wait_micros(uint32_t *word, uint32_t expected, int64_t micros) {
    long timeout[2] = {(long)(micros / 1000000), (long)(micros % 1000000) * 1000};
    kt_syscall(KT_SYS_FUTEX, (long)word, KT_FUTEX_WAIT_PRIVATE, (long)expected,
               micros < 0 ? 0 : (long)timeout, 0, 0);
}

/* A wait woken by a SHARED wake, which is the one the kernel makes when a thread it was told to
   clear the id word of ends. */
static inline void kt_sys_futex_wait_shared(uint32_t *word, uint32_t expected) {
    kt_syscall(KT_SYS_FUTEX, (long)word, 0 /* FUTEX_WAIT */, (long)expected, 0, 0, 0);
}

static inline void kt_sys_futex_wake(uint32_t *word, int count) {
    kt_syscall(KT_SYS_FUTEX, (long)word, KT_FUTEX_WAKE_PRIVATE, count, 0, 0, 0);
}

/* `clock_gettime` as the kernel answers it: the vDSO's own function when the process has one, which
   reads the clock without entering the kernel, and the system call otherwise. Same result either
   way; `time` is a `struct timespec`, two longs. Defined in krusty_start.c. */
long kt_sys_clock_gettime(long clock, long *time);

/* CLOCK_MONOTONIC in nanoseconds, the clock every platform's timed wait is measured on. */
static inline int64_t kt_os_monotonic_ns(void) {
    long now[2] = {0, 0};
    kt_sys_clock_gettime(1 /* CLOCK_MONOTONIC */, now);
    return (int64_t)now[0] * INT64_C(1000000000) + now[1];
}

/* CLOCK_REALTIME in nanoseconds since the Unix epoch. */
static inline int64_t kt_os_realtime_ns(void) {
    long now[2] = {0, 0};
    kt_syscall(KT_SYS_CLOCK_GETTIME, 0 /* CLOCK_REALTIME */, (long)now, 0, 0, 0, 0);
    return (int64_t)now[0] * INT64_C(1000000000) + now[1];
}

#else
#error "krusty native: unsupported operating system"
#endif

#endif /* KRUSTY_SYS_H */
