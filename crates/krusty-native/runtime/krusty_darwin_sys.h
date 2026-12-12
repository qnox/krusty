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

#endif /* KRUSTY_DARWIN_SYS_H */
