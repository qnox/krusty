/* krusty native runtime: `kotlin.native.Platform`, the `@GCUnsafeCall("Konan_Platform_*")` entries the
   standard library reads the target's facts through. The enum values are Kotlin/Native's own
   (`OsFamily` and `CpuArchitecture` ordinals). */
#include "krusty_posix.h"

char *getenv(const char *name);
long sysconf(int name);

#define KT_OS_UNKNOWN 0
#define KT_OS_MACOSX 1
#define KT_OS_LINUX 3
#define KT_OS_WINDOWS 4

#define KT_CPU_UNKNOWN 0
#define KT_CPU_ARM64 2
#define KT_CPU_X64 4

int32_t Konan_Platform_getAvailableProcessors(void) {
    long count = sysconf(KT_SC_NPROCESSORS_ONLN);
    return count > 0 ? (int32_t)count : 1;
}

/* The value of `KOTLIN_NATIVE_AVAILABLE_PROCESSORS`, or null when it is unset. */
KRef Konan_Platform_getAvailableProcessorsEnv(void) {
    const char *value = getenv("KOTLIN_NATIVE_AVAILABLE_PROCESSORS");
    if (value == NULL) {
        return NULL;
    }
    kt_int length = 0;
    while (value[length] != '\0') {
        length++;
    }
    return kt_string_utf8(value, length);
}

bool Konan_Platform_isLittleEndian(void) { return true; }

bool Konan_Platform_canAccessUnaligned(void) {
#if defined(__x86_64__) || defined(__aarch64__)
    return true;
#else
    return false;
#endif
}

bool Konan_Platform_isDebugBinary(void) { return false; }

int32_t Konan_Platform_getOsFamily(void) {
#if defined(__linux__)
    return KT_OS_LINUX;
#elif defined(__APPLE__)
    return KT_OS_MACOSX;
#elif defined(_WIN32)
    return KT_OS_WINDOWS;
#else
    return KT_OS_UNKNOWN;
#endif
}

int32_t Konan_Platform_getCpuArchitecture(void) {
#if defined(__x86_64__)
    return KT_CPU_X64;
#elif defined(__aarch64__)
    return KT_CPU_ARM64;
#else
    return KT_CPU_UNKNOWN;
#endif
}
