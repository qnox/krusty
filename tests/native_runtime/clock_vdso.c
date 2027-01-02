/* A clock read goes through the kernel's vDSO when the process has one, so a timestamp costs no
   system call, and answers the same time the system call does. The runtime's process entry has
   already looked the vDSO up; looking again from the same auxiliary vector must find it. */
#include "driver_posix.h"
#include "krusty_internal.h"

#include <stdlib.h>
#include <time.h>

static long nanos(const long *time) { return time[0] * 1000000000L + time[1]; }

void kt_program_entry(void) {
    DRIVER_CHECK(kt_vdso_clock_init(kt_process_environment()) == 1,
                 "the process has a vDSO and the runtime did not find its clock");
    for (long clock = 0; clock <= 1; clock++) {
        long through_vdso[2] = {0, 0};
        long through_kernel[2] = {0, 0};
        DRIVER_CHECK(kt_sys_clock_gettime(clock, through_vdso) == 0, "the vDSO clock failed");
        DRIVER_CHECK(kt_syscall(KT_SYS_CLOCK_GETTIME, clock, (long)through_kernel, 0, 0, 0, 0) == 0,
                     "the system call failed");
        /* The system call runs second, so it is never earlier, and a second is far more than the
           microseconds between the two reads. */
        DRIVER_CHECK(nanos(through_kernel) >= nanos(through_vdso) &&
                         nanos(through_kernel) - nanos(through_vdso) < 1000000000L,
                     "the vDSO clock and the system call disagree");
    }
    long first[2] = {0, 0};
    kt_sys_clock_gettime(1, first);
    for (int i = 0; i < 100000; i++) {
        long now[2] = {0, 0};
        kt_sys_clock_gettime(1, now);
        DRIVER_CHECK(nanos(now) >= nanos(first), "the monotonic clock went backwards");
        first[0] = now[0];
        first[1] = now[1];
    }
    long posix_now[2] = {0, 0};
    DRIVER_CHECK(clock_gettime(1, (struct timespec *)posix_now) == 0 &&
                     nanos(posix_now) >= nanos(first),
                 "clock_gettime did not advance past the monotonic read");
    long refused[2] = {0, 0};
    DRIVER_CHECK(kt_sys_clock_gettime(12345, refused) < 0, "an unknown clock was answered");
    uintptr_t bottom = 0;
    kt_runtime_init(&bottom);
    kt_gc_collect();
    Kotlin_native_internal_GC_collect(NULL);
    driver_say("OK\n");
    exit(0);
}
