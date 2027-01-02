/* krusty native runtime, POSIX layer: sockets and epoll. Each function is its system call: the
   address structures, socket options and `struct epoll_event` (packed on x86_64, naturally aligned
   elsewhere, the same in glibc and the kernel) pass through untouched. Hand-written freestanding C;
   see krusty_posix.h. */
#include "krusty_posix.h"

int socket(int domain, int type, int protocol) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_SOCKET, domain, type, protocol, 0, 0, 0));
}

int bind(int fd, const void *address, unsigned length) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_BIND, fd, (long)address, length, 0, 0, 0));
}

int listen(int fd, int backlog) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_LISTEN, fd, backlog, 0, 0, 0, 0));
}

int accept4(int fd, void *address, unsigned *length, int flags) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_ACCEPT4, fd, (long)address, (long)length, flags, 0, 0));
}

int accept(int fd, void *address, unsigned *length) { return accept4(fd, address, length, 0); }

int connect(int fd, const void *address, unsigned length) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_CONNECT, fd, (long)address, length, 0, 0, 0));
}

int getsockname(int fd, void *address, unsigned *length) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_GETSOCKNAME, fd, (long)address, (long)length, 0, 0, 0));
}

int getpeername(int fd, void *address, unsigned *length) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_GETPEERNAME, fd, (long)address, (long)length, 0, 0, 0));
}

int setsockopt(int fd, int level, int name, const void *value, unsigned length) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_SETSOCKOPT, fd, level, name, (long)value, length, 0));
}

int getsockopt(int fd, int level, int name, void *value, unsigned *length) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_GETSOCKOPT, fd, level, name, (long)value, (long)length, 0));
}

long sendto(int fd, const void *bytes, size_t length, int flags, const void *address,
            unsigned address_length) {
    return kt_posix_result(kt_syscall(KT_SYS_SENDTO, fd, (long)bytes, (long)length, flags,
                                      (long)address, address_length));
}

long send(int fd, const void *bytes, size_t length, int flags) {
    return sendto(fd, bytes, length, flags, NULL, 0);
}

long recvfrom(int fd, void *bytes, size_t length, int flags, void *address,
              unsigned *address_length) {
    return kt_posix_result(kt_syscall(KT_SYS_RECVFROM, fd, (long)bytes, (long)length, flags,
                                      (long)address, (long)address_length));
}

long recv(int fd, void *bytes, size_t length, int flags) {
    return recvfrom(fd, bytes, length, flags, NULL, NULL);
}

int shutdown(int fd, int how) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_SHUTDOWN, fd, how, 0, 0, 0, 0));
}

int epoll_create1(int flags) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_EPOLL_CREATE1, flags, 0, 0, 0, 0, 0));
}

int epoll_create(int size) {
    if (size <= 0) {
        *__errno_location() = KT_EINVAL;
        return -1;
    }
    return epoll_create1(0);
}

int epoll_ctl(int fd, int operation, int target, void *event) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_EPOLL_CTL, fd, operation, target, (long)event, 0, 0));
}

/* `epoll_pwait` with no mask is `epoll_wait`, and the generic table has only the former. The last
   argument is the size of the kernel's signal set, ignored with no set. */
int epoll_wait(int fd, void *events, int capacity, int timeout) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_EPOLL_PWAIT, fd, (long)events, capacity, timeout, 0, 8));
}

/* `pselect`: the kernel's `pselect6` takes the signal mask as a pointer to the set and its size in
   a two-word block, and the set is the kernel's 8 bytes, the front of glibc's larger `sigset_t`. */
int pselect(int count, void *reads, void *writes, void *errors, const void *timeout,
            const void *mask) {
    long block[2] = {(long)mask, 8};
    /* The kernel writes the time left back into the timeout; the C library's `pselect` leaves the
       caller's alone, so the kernel gets a copy. */
    long remaining[2];
    if (timeout != NULL) {
        memcpy(remaining, timeout, sizeof(remaining));
    }
    return (int)kt_posix_result(kt_syscall(KT_SYS_PSELECT6, count, (long)reads, (long)writes,
                                           (long)errors, timeout == NULL ? 0 : (long)remaining,
                                           mask == NULL ? 0 : (long)block));
}

/* ---- address text: inet_ntop and inet_pton ----------------------------------------------------
   The C library's presentation forms of an IPv4 or IPv6 address, as glibc writes and reads them:
   dotted decimal; lowercase hexadecimal groups, the first longest run of two or more zero groups
   written `::`, an IPv4-mapped or -compatible address ending in dotted decimal. */

#define KT_AF_INET 2
#define KT_AF_INET6 10
#define KT_EAFNOSUPPORT 97
#define KT_ENOSPC 28
#define KT_INET_ADDRSTRLEN 16
#define KT_INET6_ADDRSTRLEN 46

/* The dotted decimal of the four bytes `bytes`, with its end NUL, written at `out`; its length
   without the NUL. */
static size_t kt_inet4_text(const unsigned char *bytes, char *out) {
    size_t length = 0;
    for (int index = 0; index < 4; index++) {
        unsigned value = bytes[index];
        if (index != 0) {
            out[length++] = '.';
        }
        if (value >= 100) {
            out[length++] = (char)('0' + value / 100);
        }
        if (value >= 10) {
            out[length++] = (char)('0' + value / 10 % 10);
        }
        out[length++] = (char)('0' + value % 10);
    }
    out[length] = '\0';
    return length;
}

static size_t kt_inet6_text(const unsigned char *bytes, char *out) {
    unsigned words[8];
    for (int index = 0; index < 8; index++) {
        words[index] = (unsigned)bytes[index * 2] << 8 | bytes[index * 2 + 1];
    }
    /* The first longest run of zero groups; one group alone is not abbreviated. */
    int best_base = -1;
    int best_length = 0;
    int run_base = -1;
    int run_length = 0;
    for (int index = 0; index < 8; index++) {
        if (words[index] == 0) {
            if (run_base == -1) {
                run_base = index;
                run_length = 1;
            } else {
                run_length++;
            }
            if (run_length > best_length) {
                best_base = run_base;
                best_length = run_length;
            }
        } else {
            run_base = -1;
        }
    }
    if (best_length < 2) {
        best_base = -1;
    }
    size_t length = 0;
    for (int index = 0; index < 8; index++) {
        if (best_base != -1 && index >= best_base && index < best_base + best_length) {
            if (index == best_base) {
                out[length++] = ':';
            }
            continue;
        }
        if (index != 0) {
            out[length++] = ':';
        }
        /* `::a.b.c.d` and `::ffff:a.b.c.d`: the last two groups are an IPv4 address. */
        if (index == 6 && best_base == 0 &&
            (best_length == 6 || (best_length == 7 && words[7] != 0x0001) ||
             (best_length == 5 && words[5] == 0xffff))) {
            length += kt_inet4_text(bytes + 12, out + length);
            return length;
        }
        int started = 0;
        for (int shift = 12; shift >= 0; shift -= 4) {
            unsigned digit = words[index] >> shift & 0xf;
            if (digit != 0 || started || shift == 0) {
                out[length++] = (char)(digit < 10 ? '0' + digit : 'a' + digit - 10);
                started = 1;
            }
        }
    }
    if (best_base != -1 && best_base + best_length == 8) {
        out[length++] = ':';
    }
    out[length] = '\0';
    return length;
}

const char *inet_ntop(int family, const void *source, char *destination, unsigned size) {
    char text[KT_INET6_ADDRSTRLEN];
    size_t length;
    if (family == KT_AF_INET) {
        length = kt_inet4_text((const unsigned char *)source, text);
    } else if (family == KT_AF_INET6) {
        length = kt_inet6_text((const unsigned char *)source, text);
    } else {
        *__errno_location() = KT_EAFNOSUPPORT;
        return NULL;
    }
    if (length + 1 > size) {
        *__errno_location() = KT_ENOSPC;
        return NULL;
    }
    for (size_t index = 0; index <= length; index++) {
        destination[index] = text[index];
    }
    return destination;
}

/* Four decimal octets without a leading zero, to `out`; the length of the text it read, or 0. */
static int kt_inet4_parse(const char *text, unsigned char *out) {
    int octets = 0;
    int digits = 0;
    unsigned value = 0;
    for (const char *cursor = text;; cursor++) {
        char c = *cursor;
        if (c >= '0' && c <= '9') {
            if (digits != 0 && value == 0) {
                return 0;
            }
            value = value * 10 + (unsigned)(c - '0');
            if (value > 255) {
                return 0;
            }
            digits++;
        } else if (c == '.' && digits != 0 && octets < 3) {
            out[octets++] = (unsigned char)value;
            value = 0;
            digits = 0;
        } else if (c == '\0' && digits != 0 && octets == 3) {
            out[octets] = (unsigned char)value;
            return 1;
        } else {
            return 0;
        }
    }
}

static int kt_inet6_parse(const char *text, unsigned char *out) {
    unsigned char bytes[16];
    for (int index = 0; index < 16; index++) {
        bytes[index] = 0;
    }
    int length = 0;
    int gap = -1;
    const char *cursor = text;
    if (*cursor == ':') {
        if (*++cursor != ':') {
            return 0;
        }
    }
    const char *group_start = cursor;
    int digits = 0;
    unsigned value = 0;
    for (;; cursor++) {
        char c = *cursor;
        int digit = c >= '0' && c <= '9'   ? c - '0'
                    : c >= 'a' && c <= 'f' ? c - 'a' + 10
                    : c >= 'A' && c <= 'F' ? c - 'A' + 10
                                           : -1;
        if (digit >= 0) {
            if (digits == 4) {
                return 0;
            }
            value = value << 4 | (unsigned)digit;
            digits++;
        } else if (c == ':') {
            group_start = cursor + 1;
            if (digits == 0) {
                if (gap != -1) {
                    return 0;
                }
                gap = length;
            } else if (cursor[1] == '\0' || length + 2 > 16) {
                return 0;
            } else {
                bytes[length++] = (unsigned char)(value >> 8);
                bytes[length++] = (unsigned char)value;
                digits = 0;
                value = 0;
            }
        } else if (c == '.' && length + 4 <= 16 && kt_inet4_parse(group_start, bytes + length)) {
            length += 4;
            digits = 0;
            break;
        } else if (c == '\0') {
            break;
        } else {
            return 0;
        }
    }
    if (digits != 0) {
        if (length + 2 > 16) {
            return 0;
        }
        bytes[length++] = (unsigned char)(value >> 8);
        bytes[length++] = (unsigned char)value;
    }
    if (gap != -1) {
        /* The groups after the gap move to the end of the address. */
        int tail = length - gap;
        if (length == 16) {
            return 0;
        }
        for (int index = 1; index <= tail; index++) {
            bytes[16 - index] = bytes[gap + tail - index];
            bytes[gap + tail - index] = 0;
        }
        length = 16;
    }
    if (length != 16) {
        return 0;
    }
    for (int index = 0; index < 16; index++) {
        out[index] = bytes[index];
    }
    return 1;
}

int inet_pton(int family, const char *source, void *destination) {
    if (family == KT_AF_INET) {
        return kt_inet4_parse(source, (unsigned char *)destination);
    }
    if (family == KT_AF_INET6) {
        return kt_inet6_parse(source, (unsigned char *)destination);
    }
    *__errno_location() = KT_EAFNOSUPPORT;
    return -1;
}
