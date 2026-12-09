/* The synchronisation attributes of the POSIX layer, against glibc's own: mutex kinds with their
   error answers, condition clocks, timed waits that time out on either clock, and `strerror`'s
   messages. Everything here also passes against glibc itself, which is how the expectations were
   written. */
#include "driver_posix.h"

#include <pthread.h>
#include <time.h>

/* The layouts the layer reads in place of a call: a statically initialised or `memset` object has
   to mean the same thing to both. */
_Static_assert(__builtin_offsetof(pthread_mutex_t, __data.__lock) == 0, "mutex lock");
_Static_assert(__builtin_offsetof(pthread_mutex_t, __data.__count) == 4, "mutex count");
_Static_assert(__builtin_offsetof(pthread_mutex_t, __data.__owner) == 8, "mutex owner");
_Static_assert(__builtin_offsetof(pthread_mutex_t, __data.__nusers) == 12, "mutex users");
_Static_assert(__builtin_offsetof(pthread_mutex_t, __data.__kind) == 16, "mutex kind");
/* Where glibc keeps a condition variable's clock is not stable: 2.43 dropped `__g_refs`, which moved
   `__wrefs` from byte 36 to 28. Only the runtime reads the clock back, and the all-zero static
   initialiser is REALTIME under every layout, so only the size is pinned. */
_Static_assert(sizeof(pthread_cond_t) == 48, "condition size");

static long long now_nanos(int clock) {
    struct timespec now;
    DRIVER_CHECK(clock_gettime(clock, &now) == 0, "clock_gettime failed");
    return (long long)now.tv_sec * 1000000000LL + now.tv_nsec;
}

static struct timespec deadline_after(int clock, long long nanos) {
    long long at = now_nanos(clock) + nanos;
    struct timespec deadline = {.tv_sec = at / 1000000000LL, .tv_nsec = at % 1000000000LL};
    return deadline;
}

static void check_mutex_kinds(void) {
    pthread_mutexattr_t attributes;
    int type = -1;
    DRIVER_CHECK(pthread_mutexattr_init(&attributes) == 0 &&
                     pthread_mutexattr_gettype(&attributes, &type) == 0 &&
                     type == PTHREAD_MUTEX_NORMAL,
                 "a fresh attribute is not NORMAL");
    DRIVER_CHECK(pthread_mutexattr_settype(&attributes, 4) == EINVAL &&
                     pthread_mutexattr_settype(&attributes, -1) == EINVAL,
                 "an unknown mutex type was accepted");
    int kinds[] = {PTHREAD_MUTEX_NORMAL, PTHREAD_MUTEX_RECURSIVE, PTHREAD_MUTEX_ERRORCHECK,
                   PTHREAD_MUTEX_ADAPTIVE_NP};
    for (int index = 0; index < 4; index++) {
        DRIVER_CHECK(pthread_mutexattr_settype(&attributes, kinds[index]) == 0 &&
                         pthread_mutexattr_gettype(&attributes, &type) == 0 && type == kinds[index],
                     "settype did not round-trip");
    }
    DRIVER_CHECK(pthread_mutexattr_destroy(&attributes) == 0, "pthread_mutexattr_destroy failed");

    pthread_mutex_t checked;
    DRIVER_CHECK(pthread_mutexattr_init(&attributes) == 0 &&
                     pthread_mutexattr_settype(&attributes, PTHREAD_MUTEX_ERRORCHECK) == 0 &&
                     pthread_mutex_init(&checked, &attributes) == 0,
                 "an error-checking mutex failed to initialise");
    DRIVER_CHECK(checked.__data.__kind == PTHREAD_MUTEX_ERRORCHECK, "the kind is not glibc's");
    DRIVER_CHECK(pthread_mutex_unlock(&checked) == EPERM, "unlocking a free mutex");
    DRIVER_CHECK(pthread_mutex_lock(&checked) == 0, "lock failed");
    DRIVER_CHECK(pthread_mutex_lock(&checked) == EDEADLK, "relock did not deadlock-report");
    DRIVER_CHECK(pthread_mutex_trylock(&checked) == EBUSY, "trylock of an own mutex");
    DRIVER_CHECK(pthread_mutex_destroy(&checked) == EBUSY, "destroy of a held mutex");
    DRIVER_CHECK(pthread_mutex_unlock(&checked) == 0, "unlock failed");
    DRIVER_CHECK(pthread_mutex_unlock(&checked) == EPERM, "second unlock");
    DRIVER_CHECK(pthread_mutex_destroy(&checked) == 0, "destroy failed");

    pthread_mutex_t recursive;
    DRIVER_CHECK(pthread_mutexattr_settype(&attributes, PTHREAD_MUTEX_RECURSIVE) == 0 &&
                     pthread_mutex_init(&recursive, &attributes) == 0,
                 "a recursive mutex failed to initialise");
    for (int depth = 0; depth < 3; depth++) {
        DRIVER_CHECK(pthread_mutex_lock(&recursive) == 0, "recursive lock failed");
    }
    DRIVER_CHECK(pthread_mutex_trylock(&recursive) == 0, "recursive trylock failed");
    for (int depth = 0; depth < 4; depth++) {
        DRIVER_CHECK(pthread_mutex_unlock(&recursive) == 0, "recursive unlock failed");
    }
    DRIVER_CHECK(pthread_mutex_unlock(&recursive) == EPERM, "unlock past the depth");
    DRIVER_CHECK(pthread_mutexattr_destroy(&attributes) == 0, "attribute destroy failed");

    pthread_mutex_t fixed = PTHREAD_ERRORCHECK_MUTEX_INITIALIZER_NP;
    DRIVER_CHECK(pthread_mutex_lock(&fixed) == 0 && pthread_mutex_lock(&fixed) == EDEADLK &&
                     pthread_mutex_unlock(&fixed) == 0,
                 "a statically initialised error-checking mutex");
}

static pthread_mutex_t other_lock;
static int other_answer;

static void *unlock_another_threads_mutex(void *argument) {
    (void)argument;
    other_answer = pthread_mutex_unlock(&other_lock);
    return NULL;
}

static void check_unlock_by_a_non_owner(void) {
    pthread_mutexattr_t attributes;
    DRIVER_CHECK(pthread_mutexattr_init(&attributes) == 0 &&
                     pthread_mutexattr_settype(&attributes, PTHREAD_MUTEX_ERRORCHECK) == 0 &&
                     pthread_mutex_init(&other_lock, &attributes) == 0 &&
                     pthread_mutex_lock(&other_lock) == 0,
                 "setup failed");
    pthread_t thread;
    DRIVER_CHECK(pthread_create(&thread, NULL, unlock_another_threads_mutex, NULL) == 0 &&
                     pthread_join(thread, NULL) == 0,
                 "the unlocking thread failed");
    DRIVER_CHECK(other_answer == EPERM, "a non-owner unlocked an error-checking mutex");
    DRIVER_CHECK(pthread_mutex_unlock(&other_lock) == 0, "the owner's unlock failed");
}

static void check_condition_clocks(void) {
    pthread_condattr_t attributes;
    clockid_t clock = -1;
    DRIVER_CHECK(pthread_condattr_init(&attributes) == 0 &&
                     pthread_condattr_getclock(&attributes, &clock) == 0 && clock == CLOCK_REALTIME,
                 "a fresh condition attribute is not REALTIME");
    DRIVER_CHECK(pthread_condattr_setclock(&attributes, CLOCK_MONOTONIC) == 0 &&
                     pthread_condattr_getclock(&attributes, &clock) == 0 && clock == CLOCK_MONOTONIC,
                 "setclock did not round-trip");
    DRIVER_CHECK(pthread_condattr_setclock(&attributes, CLOCK_PROCESS_CPUTIME_ID) == EINVAL &&
                     pthread_condattr_setclock(&attributes, 12345) == EINVAL,
                 "an unusable clock was accepted");
    DRIVER_CHECK(pthread_condattr_getclock(&attributes, &clock) == 0 && clock == CLOCK_MONOTONIC,
                 "a refused setclock changed the attribute");
    DRIVER_CHECK(pthread_condattr_destroy(&attributes) == 0, "pthread_condattr_destroy failed");
}

static void check_timed_wait(int clock) {
    pthread_condattr_t attributes;
    pthread_cond_t condition;
    pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
    DRIVER_CHECK(pthread_condattr_init(&attributes) == 0 &&
                     pthread_condattr_setclock(&attributes, clock) == 0 &&
                     pthread_cond_init(&condition, &attributes) == 0,
                 "condition init failed");
    DRIVER_CHECK(pthread_mutex_lock(&lock) == 0, "lock failed");

    long long before = now_nanos(clock);
    struct timespec deadline = deadline_after(clock, 50000000LL);
    DRIVER_CHECK(pthread_cond_timedwait(&condition, &lock, &deadline) == ETIMEDOUT,
                 "an unsignalled timed wait did not time out");
    DRIVER_CHECK(now_nanos(clock) - before >= 50000000LL, "the wait ended before its deadline");
    DRIVER_CHECK(pthread_mutex_trylock(&lock) == EBUSY, "the mutex was not held again");

    struct timespec past = deadline_after(clock, -1000000000LL);
    DRIVER_CHECK(pthread_cond_timedwait(&condition, &lock, &past) == ETIMEDOUT,
                 "a deadline in the past did not time out");
    struct timespec invalid = {.tv_sec = 0, .tv_nsec = 1000000000L};
    DRIVER_CHECK(pthread_cond_timedwait(&condition, &lock, &invalid) == EINVAL,
                 "a nanosecond field of a second was accepted");
    DRIVER_CHECK(pthread_mutex_unlock(&lock) == 0, "unlock failed");
}

static pthread_mutex_t signal_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t signal_condition = PTHREAD_COND_INITIALIZER;
static int signalled;

static void *signal_later(void *argument) {
    (void)argument;
    struct timespec pause = {.tv_sec = 0, .tv_nsec = 20000000L};
    nanosleep(&pause, NULL);
    pthread_mutex_lock(&signal_lock);
    signalled = 1;
    pthread_cond_signal(&signal_condition);
    pthread_mutex_unlock(&signal_lock);
    return NULL;
}

static void check_timed_wait_is_signalled(void) {
    pthread_t thread;
    DRIVER_CHECK(pthread_create(&thread, NULL, signal_later, NULL) == 0, "pthread_create failed");
    pthread_mutex_lock(&signal_lock);
    struct timespec deadline = deadline_after(CLOCK_REALTIME, 5000000000LL);
    int answer = 0;
    while (!signalled && answer == 0) {
        answer = pthread_cond_timedwait(&signal_condition, &signal_lock, &deadline);
    }
    DRIVER_CHECK(answer == 0 && signalled, "a signal did not end the timed wait");
    pthread_mutex_unlock(&signal_lock);
    DRIVER_CHECK(pthread_join(thread, NULL) == 0, "pthread_join failed");
}

static void check_strerror(void) {
    DRIVER_CHECK(strcmp(strerror(0), "Success") == 0, "strerror(0)");
    DRIVER_CHECK(strcmp(strerror(ENOENT), "No such file or directory") == 0, "strerror(ENOENT)");
    DRIVER_CHECK(strcmp(strerror(EAGAIN), "Resource temporarily unavailable") == 0,
                 "strerror(EAGAIN)");
    DRIVER_CHECK(strcmp(strerror(EDEADLK), "Resource deadlock avoided") == 0, "strerror(EDEADLK)");
    DRIVER_CHECK(strcmp(strerror(ETIMEDOUT), "Connection timed out") == 0, "strerror(ETIMEDOUT)");
    DRIVER_CHECK(strcmp(strerror(133), "Memory page has hardware error") == 0, "strerror(133)");
    DRIVER_CHECK(strcmp(strerror(41), "Unknown error 41") == 0, "unused number 41");
    DRIVER_CHECK(strcmp(strerror(134), "Unknown error 134") == 0, "first number past the table");
    DRIVER_CHECK(strcmp(strerror(-1), "Unknown error -1") == 0, "negative number");
    DRIVER_CHECK(strcmp(strerror(-2147483647 - 1), "Unknown error -2147483648") == 0, "INT_MIN");
    /* A later table lookup leaves the unknown-error text alone. */
    char *unknown = strerror(777);
    DRIVER_CHECK(strcmp(strerror(EPERM), "Operation not permitted") == 0 &&
                     strcmp(unknown, "Unknown error 777") == 0,
                 "a table lookup disturbed the unknown-error text");
}

void kt_program_entry(void) {
    check_mutex_kinds();
    check_unlock_by_a_non_owner();
    check_condition_clocks();
    check_timed_wait(CLOCK_MONOTONIC);
    check_timed_wait(CLOCK_REALTIME);
    check_timed_wait_is_signalled();
    check_strerror();
    driver_say("OK\n");
}
