#ifndef KRUSTY_WINDOWS_SYS_H
#define KRUSTY_WINDOWS_SYS_H

/* Windows is LLP64. HANDLE and size_t are pointer-sized, DWORD and BOOL are 32-bit. */
__declspec(dllimport) void *GetStdHandle(uint32_t identifier);
__declspec(dllimport) uint32_t GetLastError(void);
__declspec(dllimport) int32_t ReadFile(void *handle, void *bytes, uint32_t size,
                                      uint32_t *read, void *overlapped);
__declspec(dllimport) int32_t WriteFile(void *handle, const void *bytes, uint32_t size,
                                       uint32_t *written, void *overlapped);
__declspec(dllimport) void *VirtualAlloc(void *address, size_t size, uint32_t allocation,
                                        uint32_t protection);
__declspec(dllimport) int32_t VirtualFree(void *address, size_t size, uint32_t type);
__declspec(dllimport) int32_t VirtualProtect(void *address, size_t size, uint32_t protection,
                                            uint32_t *previous);
__declspec(dllimport) __attribute__((noreturn)) void ExitProcess(uint32_t status);
__declspec(dllimport) int32_t QueryPerformanceCounter(int64_t *ticks);
__declspec(dllimport) int32_t QueryPerformanceFrequency(int64_t *ticks_per_second);

#define KT_EINTR 4
#define KT_EAGAIN 11

__attribute__((noreturn)) static inline void kt_sys_exit(int status) {
    ExitProcess((uint32_t)status);
}

static inline uint32_t kt_io_step(size_t bytes) {
    return bytes > UINT32_MAX ? UINT32_MAX : (uint32_t)bytes;
}

static inline intptr_t kt_sys_read(int fd, char *bytes, size_t size) {
    uint32_t received = 0;
    if (ReadFile(GetStdHandle((uint32_t)(-10 - fd)), bytes, kt_io_step(size), &received, NULL))
        return received;
    uint32_t error = GetLastError();
    if (error == 38 /* ERROR_HANDLE_EOF */ || error == 109 /* ERROR_BROKEN_PIPE */)
        return 0;
    if (error == 232 /* ERROR_NO_DATA */)
        return -KT_EAGAIN;
    return -1;
}

static inline void kt_sys_write(int fd, const char *bytes, size_t size) {
    void *handle = GetStdHandle((uint32_t)(-10 - fd));
    size_t total = 0;
    while (total < size) {
        uint32_t written = 0;
        if (!WriteFile(handle, bytes + total, kt_io_step(size - total), &written, NULL) || !written)
            return;
        total += written;
    }
}

static inline void *kt_os_map(size_t bytes) {
    /* MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE. */
    return VirtualAlloc(NULL, bytes, 0x3000, 4);
}

static inline void kt_os_unmap(void *base, size_t bytes) {
    (void)bytes;
    VirtualFree(base, 0, 0x8000 /* MEM_RELEASE */);
}

static inline int kt_os_protect_none(void *base, size_t bytes) {
    uint32_t previous;
    return VirtualProtect(base, bytes, 1 /* PAGE_NOACCESS */, &previous) != 0;
}

/* Called by the collector under its mutator lock. The counter frequency is stable for the boot. */
static inline int64_t kt_os_monotonic_ns(void) {
    static int64_t frequency;
    if (frequency == 0 && !QueryPerformanceFrequency(&frequency))
        return 0;
    int64_t ticks;
    if (!QueryPerformanceCounter(&ticks))
        return 0;
    int64_t seconds = ticks / frequency;
    int64_t remainder = ticks % frequency;
    int64_t nanos = (int64_t)((double)remainder * 1000000000.0 / (double)frequency);
    return seconds * INT64_C(1000000000) + nanos;
}

#endif /* KRUSTY_WINDOWS_SYS_H */
