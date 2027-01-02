/* krusty native runtime, POSIX layer: the process. The environment and auxiliary vector, `sysconf`,
   signals, clocks and sleeping, and ending the process. Hand-written freestanding C; see
   krusty_posix.h. */
#include "krusty_posix.h"

/* ---- the environment --------------------------------------------------------------------------- */

char *getenv(const char *name) {
    char **environment = kt_process_environment();
    if (environment == NULL) {
        return NULL;
    }
    for (char **entry = environment; *entry != NULL; entry++) {
        const char *at = *entry;
        const char *wanted = name;
        while (*wanted != '\0' && *at == *wanted) {
            at++;
            wanted++;
        }
        if (*wanted == '\0' && *at == '=') {
            return (char *)(at + 1);
        }
    }
    return NULL;
}

/* The value the kernel's auxiliary vector, which follows the environment's NULL on the initial
   stack, holds for `key`, or `otherwise`. */
static unsigned long kt_auxiliary_value(unsigned long key, unsigned long otherwise) {
    char **entry = kt_process_environment();
    if (entry == NULL) {
        return otherwise;
    }
    while (*entry != NULL) {
        entry++;
    }
    for (unsigned long *pair = (unsigned long *)(entry + 1); pair[0] != 0; pair += 2) {
        if (pair[0] == key) {
            return pair[1];
        }
    }
    return otherwise;
}

/* ---- sysconf ----------------------------------------------------------------------------------- */

#define KT_AT_PAGESZ 6

/* The processors this process may run on: the bits of its affinity mask, as glibc counts them. */
static long kt_processors(void) {
    unsigned long mask[16] = {0};
    long filled = kt_syscall(KT_SYS_SCHED_GETAFFINITY, 0, sizeof mask, (long)mask, 0, 0, 0);
    if (filled <= 0) {
        return 1;
    }
    long count = 0;
    for (long word = 0; word < filled / (long)sizeof(unsigned long); word++) {
        count += __builtin_popcountl(mask[word]);
    }
    return count > 0 ? count : 1;
}

/* `kotlin.native.Platform.availableProcessors` reads this: the processors the process may run on. */
kt_int kt_platform_available_processors(void) { return (kt_int)kt_processors(); }

int getpagesize(void) { return (int)kt_auxiliary_value(KT_AT_PAGESZ, 4096); }

long sysconf(int name) {
    switch (name) {
    case KT_SC_CLK_TCK:
        return 100;
    case KT_SC_OPEN_MAX:
        return 1024;
    case KT_SC_PAGESIZE:
        return getpagesize();
    case KT_SC_NPROCESSORS_CONF:
    case KT_SC_NPROCESSORS_ONLN:
        return kt_processors();
    default:
        *__errno_location() = KT_EINVAL;
        return -1;
    }
}

/* ---- signals ------------------------------------------------------------------------------------

   glibc's `struct sigaction` is the handler, a 1024-bit `sigset_t`, the flags as an int and a
   restorer, on every supported target; the kernel's is the handler, the flags as a long, the
   restorer where the architecture has one, and a 64-bit mask. Only the first word of glibc's set
   means anything to Linux, and on these little-endian targets it is the kernel's mask, so
   `sigprocmask` passes sets through. */

typedef struct {
    void *handler;
    unsigned long mask[16];
    int flags;
    void (*restorer)(void);
} KSignalAction;

typedef struct {
    void *handler;
    unsigned long flags;
#if !defined(__riscv)
    void (*restorer)(void);
#endif
    unsigned long mask;
} KKernelSignalAction;

/* Where a handler returns to: back into the kernel, which restores what the signal interrupted.
   x86_64 has no other way back. aarch64 would fall back on the vDSO's, but naming one costs
   nothing. riscv64 has only the vDSO's. */
#if defined(__x86_64__)
void kt_signal_return(void);
__asm__(".text\n"
        ".globl kt_signal_return\n"
        ".type kt_signal_return, @function\n"
        "kt_signal_return:\n"
        "  movl $15, %eax\n"
        "  syscall\n"
        "  ud2\n"
        ".size kt_signal_return, .-kt_signal_return\n");
#elif defined(__aarch64__)
void kt_signal_return(void);
__asm__(".text\n"
        ".globl kt_signal_return\n"
        ".type kt_signal_return, %function\n"
        "kt_signal_return:\n"
        "  mov x8, #139\n"
        "  svc #0\n"
        "  brk #0\n"
        ".size kt_signal_return, .-kt_signal_return\n");
#endif

int sigaction(int signal, const KSignalAction *action, KSignalAction *previous) {
    KKernelSignalAction given = {0};
    KKernelSignalAction old = {0};
    if (action != NULL) {
        given.handler = action->handler;
        given.flags = (unsigned long)(unsigned)action->flags;
        given.mask = action->mask[0];
#if !defined(__riscv)
        given.flags |= KT_SA_RESTORER;
        given.restorer = kt_signal_return;
#endif
    }
    long answer = kt_syscall(KT_SYS_RT_SIGACTION, signal, action != NULL ? (long)&given : 0,
                             previous != NULL ? (long)&old : 0, 8, 0, 0);
    if (answer < 0) {
        return (int)kt_posix_result(answer);
    }
    if (previous != NULL) {
        memset(previous, 0, sizeof(KSignalAction));
        previous->handler = old.handler;
        previous->flags = (int)old.flags;
        previous->mask[0] = old.mask;
#if !defined(__riscv)
        previous->restorer = old.restorer;
#endif
    }
    return 0;
}

/* `signal` as glibc defines it: BSD semantics, the handler staying installed and an interrupted
   system call restarted. SIG_ERR, -1, on failure. */
void *signal(int number, void *handler) {
    KSignalAction action = {0};
    KSignalAction previous;
    action.handler = handler;
    action.flags = KT_SA_RESTART;
    if (sigaction(number, &action, &previous) < 0) {
        return (void *)-1;
    }
    return previous.handler;
}

int sigemptyset(unsigned long *set) {
    memset(set, 0, 16 * sizeof(unsigned long));
    return 0;
}

int sigfillset(unsigned long *set) {
    memset(set, 0xff, 16 * sizeof(unsigned long));
    return 0;
}

static bool kt_signal_number(int number) {
    if (number <= 0 || number > 64) {
        *__errno_location() = KT_EINVAL;
        return false;
    }
    return true;
}

int sigaddset(unsigned long *set, int number) {
    if (!kt_signal_number(number)) {
        return -1;
    }
    set[(number - 1) / 64] |= 1ul << ((number - 1) % 64);
    return 0;
}

int sigdelset(unsigned long *set, int number) {
    if (!kt_signal_number(number)) {
        return -1;
    }
    set[(number - 1) / 64] &= ~(1ul << ((number - 1) % 64));
    return 0;
}

int sigismember(const unsigned long *set, int number) {
    if (!kt_signal_number(number)) {
        return -1;
    }
    return (set[(number - 1) / 64] >> ((number - 1) % 64)) & 1;
}

int sigprocmask(int how, const unsigned long *set, unsigned long *previous) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_RT_SIGPROCMASK, how, (long)set, (long)previous, 8, 0, 0));
}

/* The same call, which on Linux masks the calling thread's signals alone; an error number rather
   than errno. */
__attribute__((weak)) int pthread_sigmask(int how, const unsigned long *set, unsigned long *previous) {
    long answer = kt_syscall(KT_SYS_RT_SIGPROCMASK, how, (long)set, (long)previous, 8, 0, 0);
    return answer < 0 ? (int)-answer : 0;
}

int getpid(void) { return (int)kt_syscall(KT_SYS_GETPID, 0, 0, 0, 0, 0, 0); }

int kill(int process, int number) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_KILL, process, number, 0, 0, 0, 0));
}

/* The calling thread, not the process: a process-directed signal may run its handler on any thread
   that does not block it, where `raise` promises the caller's. */
int raise(int number) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_TGKILL, getpid(), kt_sys_gettid(), number, 0, 0, 0));
}

/* ---- clocks and sleeping ------------------------------------------------------------------------

   `struct timespec` is two longs, seconds and nanoseconds, in glibc and the kernel alike. */

int clock_gettime(int clock, void *time) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_CLOCK_GETTIME, clock, (long)time, 0, 0, 0, 0));
}

/* `kotlin.system.getTimeNanos`, which the Native standard library declares `external` with
   `@GCUnsafeCall("Kotlin_system_getSteadyTimeNanos")`: Kotlin/Native reads the steady clock,
   which on Linux is `CLOCK_MONOTONIC`. */
kt_long Kotlin_system_getSteadyTimeNanos(void) {
    long now[2] = {0, 0};
    kt_syscall(KT_SYS_CLOCK_GETTIME, 1 /* CLOCK_MONOTONIC */, (long)now, 0, 0, 0, 0);
    return (kt_long)now[0] * 1000000000 + now[1];
}

long time(long *into) {
    long now[2];
    kt_syscall(KT_SYS_CLOCK_GETTIME, 0 /* CLOCK_REALTIME */, (long)now, 0, 0, 0, 0);
    if (into != NULL) {
        *into = now[0];
    }
    return now[0];
}

/* `gmtime_r`: glibc's 64-bit `struct tm` is nine ints, then the offset east of UTC and the zone
   name, which for `gmtime_r` are 0 and "GMT". The date comes from the day count by the civil
   calendar's 400-year cycle; a year that does not fit an int is EOVERFLOW. */
typedef struct {
    int seconds, minutes, hours, day, month, year, weekday, yearday, daylight;
    long offset;
    const char *zone;
} KTm;

void *gmtime_r(const long *when, void *result) {
    KTm *tm = (KTm *)result;
    long seconds = *when;
    long days = seconds / 86400;
    long left = seconds % 86400;
    if (left < 0) {
        left += 86400;
        days--;
    }
    long shifted = days + 719468; /* days since 0000-03-01 */
    long era = (shifted >= 0 ? shifted : shifted - 146096) / 146097;
    long day_of_era = shifted - era * 146097;
    long year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    long year = year_of_era + era * 400;
    long day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    long month_index = (5 * day_of_year + 2) / 153;
    long day = day_of_year - (153 * month_index + 2) / 5 + 1;
    long month = month_index < 10 ? month_index + 3 : month_index - 9;
    if (month <= 2) {
        year++;
    }
    if (year - 1900 > 2147483647L || year - 1900 < -2147483648L) {
        *__errno_location() = KT_EOVERFLOW;
        return NULL;
    }
    int leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    static const int before_month[12] = {0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334};
    long weekday = (days + 4) % 7; /* 1970-01-01 was a Thursday */
    tm->seconds = (int)(left % 60);
    tm->minutes = (int)(left / 60 % 60);
    tm->hours = (int)(left / 3600);
    tm->day = (int)day;
    tm->month = (int)month - 1;
    tm->year = (int)(year - 1900);
    tm->weekday = (int)(weekday < 0 ? weekday + 7 : weekday);
    tm->yearday = before_month[month - 1] + (int)day - 1 + (leap && month > 2 ? 1 : 0);
    tm->daylight = 0;
    tm->offset = 0;
    tm->zone = "GMT";
    return tm;
}

/* `struct timeval`: seconds and microseconds. The time zone argument is obsolete; glibc ignores
   it too. */
int gettimeofday(long *time, void *zone) {
    (void)zone;
    long now[2];
    long answer = kt_syscall(KT_SYS_CLOCK_GETTIME, 0, (long)now, 0, 0, 0, 0);
    if (answer < 0) {
        return (int)kt_posix_result(answer);
    }
    time[0] = now[0];
    time[1] = now[1] / 1000;
    return 0;
}

int nanosleep(const long *duration, long *remaining) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_NANOSLEEP, (long)duration, (long)remaining, 0, 0, 0, 0));
}

int usleep(unsigned microseconds) {
    long duration[2] = {microseconds / 1000000, (long)(microseconds % 1000000) * 1000};
    return nanosleep(duration, NULL);
}

unsigned sleep(unsigned seconds) {
    long duration[2] = {seconds, 0};
    long remaining[2] = {0, 0};
    if (nanosleep(duration, remaining) < 0) {
        return (unsigned)remaining[0] + (remaining[1] > 0);
    }
    return 0;
}

/* ---- ending the process -------------------------------------------------------------------------

   Writes are unbuffered, so `exit` has nothing to flush. The handlers `atexit` registered run, last
   first. `exit` and `__cxa_atexit` are weak: in a dynamic image the C library's own take their
   place, so its streams are flushed and its handlers run, and `atexit` registers with it. */

__attribute__((noreturn)) void _exit(int status) { kt_sys_exit(status); }

#define KT_ATEXIT_SLOTS 64

static struct {
    void (*function)(void *);
    void *argument;
} kt_exit_handlers[KT_ATEXIT_SLOTS];
static unsigned kt_exit_handler_count;

/* A direct C call runs outside the mutator lock, so threads can register at once: each reserves its
   slot with an atomic add and fills it afterwards. `exit` skips a slot not yet filled. */
__attribute__((weak)) int __cxa_atexit(void (*function)(void *), void *argument, void *dso) {
    (void)dso;
    unsigned slot = __atomic_fetch_add(&kt_exit_handler_count, 1, __ATOMIC_ACQ_REL);
    if (slot >= KT_ATEXIT_SLOTS) {
        __atomic_fetch_sub(&kt_exit_handler_count, 1, __ATOMIC_ACQ_REL);
        return -1;
    }
    kt_exit_handlers[slot].argument = argument;
    __atomic_store_n(&kt_exit_handlers[slot].function, function, __ATOMIC_RELEASE);
    return 0;
}

int atexit(void (*function)(void)) {
    return __cxa_atexit((void (*)(void *))function, NULL, NULL);
}

__attribute__((weak, noreturn)) void exit(int status) {
    for (;;) {
        unsigned count = __atomic_load_n(&kt_exit_handler_count, __ATOMIC_ACQUIRE);
        if (count == 0) {
            break;
        }
        __atomic_store_n(&kt_exit_handler_count, count - 1, __ATOMIC_RELEASE);
        void (*function)(void *) =
            __atomic_exchange_n(&kt_exit_handlers[count - 1].function, NULL, __ATOMIC_ACQ_REL);
        if (function != NULL) {
            function(kt_exit_handlers[count - 1].argument);
        }
    }
    kt_sys_exit(status);
}

/* SIGABRT, unblocked, so that a handler the program installed runs first; if that handler returns,
   SIGABRT again with its default action, which ends the process on the signal. A blocked SIGABRT
   would only be left pending, and the process would end with an ordinary exit status. */
__attribute__((noreturn)) void abort(void) {
    unsigned long abort_only = 1UL << (6 - 1);
    kt_syscall(KT_SYS_RT_SIGPROCMASK, 1 /* SIG_UNBLOCK */, (long)&abort_only, 0, 8, 0, 0);
    raise(6);
    KSignalAction action = {0};
    sigaction(6, &action, NULL);
    raise(6);
    kt_sys_exit(134);
}
