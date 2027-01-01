#ifndef KRUSTY_DARWIN_SYS_H
#define KRUSTY_DARWIN_SYS_H

/* Freestanding declarations for the libSystem calls used by the runtime. */
extern intptr_t read(int fd, void *buffer, size_t size);
extern intptr_t write(int fd, const void *buffer, size_t size);
extern void *mmap(void *address, size_t size, int protection, int flags, int fd, int64_t offset);
extern int munmap(void *address, size_t size);
extern int mprotect(void *address, size_t size, int protection);
extern int *__error(void);
extern uint64_t clock_gettime_nsec_np(int clock);
extern int __ulock_wait(uint32_t operation, void *address, uint64_t value, uint32_t timeout_micros);
extern int __ulock_wake(uint32_t operation, void *address, uint64_t value);
__attribute__((noreturn)) extern void _exit(int status);

#define KT_EINTR 4
#define KT_EAGAIN 35

__attribute__((noreturn)) static inline void kt_sys_exit(int status) { _exit(status); }

static inline intptr_t kt_sys_read(int fd, char *bytes, size_t size) {
    intptr_t count = read(fd, bytes, size);
    return count < 0 ? -*__error() : count;
}

static inline void kt_sys_write(int fd, const char *bytes, size_t size) {
    size_t written = 0;
    while (written < size) {
        intptr_t step = write(fd, bytes + written, size - written);
        if (step < 0) {
            int error = *__error();
            if (error == KT_EINTR || error == KT_EAGAIN)
                continue;
        }
        if (step <= 0)
            return;
        written += (size_t)step;
    }
}

static inline void *kt_os_map(size_t bytes) {
    /* PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE. */
    void *base = mmap(NULL, bytes, 3, 0x1002, -1, 0);
    return base == (void *)(intptr_t)-1 ? NULL : base;
}

static inline void kt_os_unmap(void *base, size_t bytes) { munmap(base, bytes); }

static inline int kt_os_protect_none(void *base, size_t bytes) {
    return mprotect(base, bytes, 0 /* PROT_NONE */) == 0;
}

static inline int64_t kt_os_monotonic_ns(void) {
    return (int64_t)clock_gettime_nsec_np(6 /* CLOCK_MONOTONIC */);
}

/* CLOCK_REALTIME in nanoseconds since the Unix epoch. */
static inline int64_t kt_os_realtime_ns(void) {
    return (int64_t)clock_gettime_nsec_np(0 /* CLOCK_REALTIME */);
}

/* Sleep while `*word` still holds `expected`, and wake sleepers on `word`: libSystem's address wait,
   the primitive its own locks sleep on. A wait can return early, so a caller re-checks its
   condition. A negative count waits without limit; a count past the 32-bit microsecond timeout waits
   for the longest one. */
#define KT_ULOCK_COMPARE_AND_WAIT 1
#define KT_ULOCK_WAKE_ALL 0x100

static inline void kt_sys_futex_wait_micros(uint32_t *word, uint32_t expected, int64_t micros) {
    uint32_t timeout = micros < 0 ? 0 /* no limit */
                       : micros == 0 ? 1
                       : micros > UINT32_MAX ? UINT32_MAX
                                             : (uint32_t)micros;
    __ulock_wait(KT_ULOCK_COMPARE_AND_WAIT, word, expected, timeout);
}

static inline void kt_sys_futex_wake(uint32_t *word, int count) {
    __ulock_wake(KT_ULOCK_COMPARE_AND_WAIT | (count == 1 ? 0 : KT_ULOCK_WAKE_ALL), word, 0);
}

#endif /* KRUSTY_DARWIN_SYS_H */
