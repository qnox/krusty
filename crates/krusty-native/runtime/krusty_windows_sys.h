#ifndef KRUSTY_WINDOWS_SYS_H
#define KRUSTY_WINDOWS_SYS_H

/* Windows is LLP64. HANDLE and size_t are pointer-sized, DWORD and BOOL are 32-bit. */
__declspec(dllimport) void *GetStdHandle(uint32_t identifier);
__declspec(dllimport) uint32_t GetLastError(void);
__declspec(dllimport) int32_t ReadFile(void *handle, void *bytes, uint32_t size,
                                      uint32_t *read, void *overlapped);
__declspec(dllimport) int32_t WriteFile(void *handle, const void *bytes, uint32_t size,
                                       uint32_t *written, void *overlapped);
__declspec(dllimport) int32_t GetConsoleMode(void *handle, uint32_t *mode);
__declspec(dllimport) int32_t ReadConsoleW(void *handle, uint16_t *units, uint32_t size,
                                          uint32_t *read, void *control);
__declspec(dllimport) int32_t WriteConsoleW(void *handle, const uint16_t *units, uint32_t size,
                                           uint32_t *written, void *reserved);
__declspec(dllimport) int32_t MultiByteToWideChar(uint32_t code_page, uint32_t flags,
                                                 const char *source, int32_t length,
                                                 uint16_t *out, int32_t capacity);
__declspec(dllimport) int32_t WideCharToMultiByte(uint32_t code_page, uint32_t flags,
                                                 const uint16_t *source, int32_t length,
                                                 char *out, int32_t capacity,
                                                 const char *replacement, int32_t *used_replacement);
__declspec(dllimport) void *VirtualAlloc(void *address, size_t size, uint32_t allocation,
                                        uint32_t protection);
__declspec(dllimport) int32_t VirtualFree(void *address, size_t size, uint32_t type);
__declspec(dllimport) int32_t VirtualProtect(void *address, size_t size, uint32_t protection,
                                            uint32_t *previous);
__declspec(dllimport) __attribute__((noreturn)) void ExitProcess(uint32_t status);
__declspec(dllimport) int32_t WaitOnAddress(volatile void *address, void *compare, size_t size,
                                           uint32_t milliseconds);
__declspec(dllimport) void WakeByAddressSingle(void *address);
__declspec(dllimport) void WakeByAddressAll(void *address);
__declspec(dllimport) int32_t QueryPerformanceCounter(int64_t *ticks);
__declspec(dllimport) int32_t QueryPerformanceFrequency(int64_t *ticks_per_second);
__declspec(dllimport) void GetSystemTimePreciseAsFileTime(int64_t *hundred_nanoseconds_since_1601);

#define KT_EINTR 4
#define KT_EAGAIN 11

__attribute__((noreturn)) static inline void kt_sys_exit(int status) {
    ExitProcess((uint32_t)status);
}

static inline uint32_t kt_io_step(size_t bytes) {
    return bytes > UINT32_MAX ? UINT32_MAX : (uint32_t)bytes;
}

#define KT_CONSOLE_CHUNK 128
#define KT_CP_UTF8 65001

/* Standard input is a byte stream to the line reader even when its console handle supplies UTF-16.
   Keep the encoded remainder for small reads and a high surrogate split between console reads. */
static inline intptr_t kt_console_read(void *handle, char *bytes, size_t size) {
    static char encoded[3 * (KT_CONSOLE_CHUNK + 1)];
    static size_t start, end;
    static uint16_t high_surrogate;
    while (start == end) {
        uint16_t units[KT_CONSOLE_CHUNK + 1];
        uint32_t prefix = high_surrogate != 0;
        units[0] = high_surrogate;
        uint32_t received = 0;
        if (!ReadConsoleW(handle, units + prefix, KT_CONSOLE_CHUNK, &received, NULL))
            return -1;
        uint32_t length = prefix + received;
        high_surrogate = 0;
        if (!length)
            return 0;
        if (received && units[length - 1] >= 0xd800 && units[length - 1] <= 0xdbff)
            high_surrogate = units[--length];
        if (!length)
            continue;
        int32_t converted = WideCharToMultiByte(KT_CP_UTF8, 0, units, (int32_t)length, encoded,
                                                (int32_t)sizeof(encoded), NULL, NULL);
        if (converted <= 0)
            return -1;
        start = 0;
        end = (size_t)converted;
    }
    size_t available = end - start;
    if (available > size)
        available = size;
    for (size_t index = 0; index < available; ++index)
        bytes[index] = encoded[start + index];
    start += available;
    return (intptr_t)available;
}

static inline void kt_console_write(void *handle, const char *bytes, size_t size) {
    while (size) {
        uint16_t units[KT_CONSOLE_CHUNK];
        size_t length = size > KT_CONSOLE_CHUNK ? KT_CONSOLE_CHUNK : size;
        if (length < size) {
            /* The next conversion must start at a UTF-8 character boundary. */
            size_t boundary = length;
            while (boundary && ((unsigned char)bytes[boundary] & 0xc0) == 0x80)
                --boundary;
            if (boundary)
                length = boundary;
        }
        int32_t converted = MultiByteToWideChar(KT_CP_UTF8, 0, bytes, (int32_t)length, units,
                                                KT_CONSOLE_CHUNK);
        if (converted <= 0)
            return;
        uint32_t sent = 0;
        while (sent < (uint32_t)converted) {
            uint32_t written = 0;
            if (!WriteConsoleW(handle, units + sent, (uint32_t)converted - sent, &written, NULL)
                || !written)
                return;
            sent += written;
        }
        bytes += length;
        size -= length;
    }
}

static inline intptr_t kt_sys_read(int fd, char *bytes, size_t size) {
    if (!size)
        return 0;
    void *handle = GetStdHandle((uint32_t)(-10 - fd));
    uint32_t mode;
    if (GetConsoleMode(handle, &mode))
        return kt_console_read(handle, bytes, size);
    uint32_t received = 0;
    if (ReadFile(handle, bytes, kt_io_step(size), &received, NULL))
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
    uint32_t mode;
    if (GetConsoleMode(handle, &mode)) {
        kt_console_write(handle, bytes, size);
        return;
    }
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

/* The wall clock in nanoseconds since the Unix epoch: the file-time clock counts 100 ns steps from
   1601-01-01, which is 11644473600 seconds earlier. */
static inline int64_t kt_os_realtime_ns(void) {
    int64_t steps;
    GetSystemTimePreciseAsFileTime(&steps);
    return (steps - INT64_C(116444736000000000)) * 100;
}

/* Sleep while `*word` still holds `expected`, and wake sleepers on `word`. A wait can return early,
   so a caller re-checks its condition. A negative count waits without limit; a timeout is rounded up
   to whole milliseconds and cut at the longest finite one. */
static inline void kt_sys_futex_wait_micros(uint32_t *word, uint32_t expected, int64_t micros) {
    uint32_t milliseconds = micros < 0 ? UINT32_MAX /* INFINITE */
                            : micros > INT64_C(4294967294) * 1000
                                ? UINT32_MAX - 1
                                : (uint32_t)((micros + 999) / 1000);
    WaitOnAddress(word, &expected, sizeof(expected), milliseconds);
}

static inline void kt_sys_futex_wake(uint32_t *word, int count) {
    if (count == 1)
        WakeByAddressSingle(word);
    else
        WakeByAddressAll(word);
}

#endif /* KRUSTY_WINDOWS_SYS_H */
