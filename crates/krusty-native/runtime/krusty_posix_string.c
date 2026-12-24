/* krusty native runtime, POSIX layer: <string.h> beyond the `memcpy` and `memset` the runtime
   itself needs. Byte at a time: compiling fast and staying portable come before these running
   fast. Hand-written freestanding C; see krusty_posix.h. */
#include "krusty_posix.h"

size_t strlen(const char *text) {
    size_t length = 0;
    while (text[length] != '\0') {
        length++;
    }
    return length;
}

size_t strnlen(const char *text, size_t limit) {
    size_t length = 0;
    while (length < limit && text[length] != '\0') {
        length++;
    }
    return length;
}

int memcmp(const void *left, const void *right, size_t length) {
    const unsigned char *a = (const unsigned char *)left;
    const unsigned char *b = (const unsigned char *)right;
    for (size_t i = 0; i < length; i++) {
        if (a[i] != b[i]) {
            return a[i] - b[i];
        }
    }
    return 0;
}

void *memmove(void *destination, const void *source, size_t length) {
    unsigned char *to = (unsigned char *)destination;
    const unsigned char *from = (const unsigned char *)source;
    /* The direction is chosen on the addresses as integers: `<` between two pointers is defined only
       within one object, and the two here are as often two allocations. */
    if ((uintptr_t)to - (uintptr_t)from >= length) {
        for (size_t i = 0; i < length; i++) {
            to[i] = from[i];
        }
    } else {
        for (size_t i = length; i > 0; i--) {
            to[i - 1] = from[i - 1];
        }
    }
    return destination;
}

void *memchr(const void *bytes, int value, size_t length) {
    const unsigned char *at = (const unsigned char *)bytes;
    for (size_t i = 0; i < length; i++) {
        if (at[i] == (unsigned char)value) {
            return (void *)(at + i);
        }
    }
    return NULL;
}

int strcmp(const char *left, const char *right) {
    while (*left != '\0' && *left == *right) {
        left++;
        right++;
    }
    return (unsigned char)*left - (unsigned char)*right;
}

int strncmp(const char *left, const char *right, size_t limit) {
    for (size_t i = 0; i < limit; i++) {
        if (left[i] != right[i] || left[i] == '\0') {
            return (unsigned char)left[i] - (unsigned char)right[i];
        }
    }
    return 0;
}

char *strchr(const char *text, int character) {
    for (;; text++) {
        if (*text == (char)character) {
            return (char *)text;
        }
        if (*text == '\0') {
            return NULL;
        }
    }
}

char *strrchr(const char *text, int character) {
    const char *found = NULL;
    for (;; text++) {
        if (*text == (char)character) {
            found = text;
        }
        if (*text == '\0') {
            return (char *)found;
        }
    }
}

char *strstr(const char *text, const char *wanted) {
    size_t length = strlen(wanted);
    for (; *text != '\0'; text++) {
        if (strncmp(text, wanted, length) == 0) {
            return (char *)text;
        }
    }
    return length == 0 ? (char *)text : NULL;
}

char *strcpy(char *destination, const char *source) {
    memcpy(destination, source, strlen(source) + 1);
    return destination;
}

char *strncpy(char *destination, const char *source, size_t limit) {
    size_t length = strnlen(source, limit);
    memcpy(destination, source, length);
    memset(destination + length, 0, limit - length);
    return destination;
}

char *strcat(char *destination, const char *source) {
    strcpy(destination + strlen(destination), source);
    return destination;
}

/* ---- strerror ----------------------------------------------------------------------------------

   glibc's own messages, byte for byte, because a program can print them: the table is what glibc
   2.39's `strerror` answers for 0..133 on Linux. Numbers glibc has no message for (41 and 58 are
   unused, and everything past the table) answer "Unknown error N" in the calling thread's own
   buffer, as glibc does. */

static const char *const kt_error_messages[] = {
    /* 0 */ "Success",
    /* 1 */ "Operation not permitted",
    /* 2 */ "No such file or directory",
    /* 3 */ "No such process",
    /* 4 */ "Interrupted system call",
    /* 5 */ "Input/output error",
    /* 6 */ "No such device or address",
    /* 7 */ "Argument list too long",
    /* 8 */ "Exec format error",
    /* 9 */ "Bad file descriptor",
    /* 10 */ "No child processes",
    /* 11 */ "Resource temporarily unavailable",
    /* 12 */ "Cannot allocate memory",
    /* 13 */ "Permission denied",
    /* 14 */ "Bad address",
    /* 15 */ "Block device required",
    /* 16 */ "Device or resource busy",
    /* 17 */ "File exists",
    /* 18 */ "Invalid cross-device link",
    /* 19 */ "No such device",
    /* 20 */ "Not a directory",
    /* 21 */ "Is a directory",
    /* 22 */ "Invalid argument",
    /* 23 */ "Too many open files in system",
    /* 24 */ "Too many open files",
    /* 25 */ "Inappropriate ioctl for device",
    /* 26 */ "Text file busy",
    /* 27 */ "File too large",
    /* 28 */ "No space left on device",
    /* 29 */ "Illegal seek",
    /* 30 */ "Read-only file system",
    /* 31 */ "Too many links",
    /* 32 */ "Broken pipe",
    /* 33 */ "Numerical argument out of domain",
    /* 34 */ "Numerical result out of range",
    /* 35 */ "Resource deadlock avoided",
    /* 36 */ "File name too long",
    /* 37 */ "No locks available",
    /* 38 */ "Function not implemented",
    /* 39 */ "Directory not empty",
    /* 40 */ "Too many levels of symbolic links",
    /* 41 */ NULL,
    /* 42 */ "No message of desired type",
    /* 43 */ "Identifier removed",
    /* 44 */ "Channel number out of range",
    /* 45 */ "Level 2 not synchronized",
    /* 46 */ "Level 3 halted",
    /* 47 */ "Level 3 reset",
    /* 48 */ "Link number out of range",
    /* 49 */ "Protocol driver not attached",
    /* 50 */ "No CSI structure available",
    /* 51 */ "Level 2 halted",
    /* 52 */ "Invalid exchange",
    /* 53 */ "Invalid request descriptor",
    /* 54 */ "Exchange full",
    /* 55 */ "No anode",
    /* 56 */ "Invalid request code",
    /* 57 */ "Invalid slot",
    /* 58 */ NULL,
    /* 59 */ "Bad font file format",
    /* 60 */ "Device not a stream",
    /* 61 */ "No data available",
    /* 62 */ "Timer expired",
    /* 63 */ "Out of streams resources",
    /* 64 */ "Machine is not on the network",
    /* 65 */ "Package not installed",
    /* 66 */ "Object is remote",
    /* 67 */ "Link has been severed",
    /* 68 */ "Advertise error",
    /* 69 */ "Srmount error",
    /* 70 */ "Communication error on send",
    /* 71 */ "Protocol error",
    /* 72 */ "Multihop attempted",
    /* 73 */ "RFS specific error",
    /* 74 */ "Bad message",
    /* 75 */ "Value too large for defined data type",
    /* 76 */ "Name not unique on network",
    /* 77 */ "File descriptor in bad state",
    /* 78 */ "Remote address changed",
    /* 79 */ "Can not access a needed shared library",
    /* 80 */ "Accessing a corrupted shared library",
    /* 81 */ ".lib section in a.out corrupted",
    /* 82 */ "Attempting to link in too many shared libraries",
    /* 83 */ "Cannot exec a shared library directly",
    /* 84 */ "Invalid or incomplete multibyte or wide character",
    /* 85 */ "Interrupted system call should be restarted",
    /* 86 */ "Streams pipe error",
    /* 87 */ "Too many users",
    /* 88 */ "Socket operation on non-socket",
    /* 89 */ "Destination address required",
    /* 90 */ "Message too long",
    /* 91 */ "Protocol wrong type for socket",
    /* 92 */ "Protocol not available",
    /* 93 */ "Protocol not supported",
    /* 94 */ "Socket type not supported",
    /* 95 */ "Operation not supported",
    /* 96 */ "Protocol family not supported",
    /* 97 */ "Address family not supported by protocol",
    /* 98 */ "Address already in use",
    /* 99 */ "Cannot assign requested address",
    /* 100 */ "Network is down",
    /* 101 */ "Network is unreachable",
    /* 102 */ "Network dropped connection on reset",
    /* 103 */ "Software caused connection abort",
    /* 104 */ "Connection reset by peer",
    /* 105 */ "No buffer space available",
    /* 106 */ "Transport endpoint is already connected",
    /* 107 */ "Transport endpoint is not connected",
    /* 108 */ "Cannot send after transport endpoint shutdown",
    /* 109 */ "Too many references: cannot splice",
    /* 110 */ "Connection timed out",
    /* 111 */ "Connection refused",
    /* 112 */ "Host is down",
    /* 113 */ "No route to host",
    /* 114 */ "Operation already in progress",
    /* 115 */ "Operation now in progress",
    /* 116 */ "Stale file handle",
    /* 117 */ "Structure needs cleaning",
    /* 118 */ "Not a XENIX named type file",
    /* 119 */ "No XENIX semaphores available",
    /* 120 */ "Is a named type file",
    /* 121 */ "Remote I/O error",
    /* 122 */ "Disk quota exceeded",
    /* 123 */ "No medium found",
    /* 124 */ "Wrong medium type",
    /* 125 */ "Operation canceled",
    /* 126 */ "Required key not available",
    /* 127 */ "Key has expired",
    /* 128 */ "Key has been revoked",
    /* 129 */ "Key was rejected by service",
    /* 130 */ "Owner died",
    /* 131 */ "State not recoverable",
    /* 132 */ "Operation not possible due to RF-kill",
    /* 133 */ "Memory page has hardware error",
};

#define KT_ERROR_MESSAGE_COUNT (sizeof(kt_error_messages) / sizeof(kt_error_messages[0]))

static char kt_shared_error_text[KT_ERROR_TEXT_BYTES];

char *strerror(int number) {
    if (number >= 0 && (size_t)number < KT_ERROR_MESSAGE_COUNT && kt_error_messages[number] != NULL) {
        return (char *)kt_error_messages[number];
    }
    KOsThread *self = kt_os_thread_self();
    char *text = self != NULL ? self->error_text : kt_shared_error_text;
    static const char prefix[] = "Unknown error ";
    memcpy(text, prefix, sizeof(prefix) - 1);
    char *cursor = text + sizeof(prefix) - 1;
    /* The magnitude as an unsigned, so INT_MIN needs no special case. */
    unsigned int magnitude = number < 0 ? 0u - (unsigned int)number : (unsigned int)number;
    char digits[12];
    int count = 0;
    do {
        digits[count++] = (char)('0' + magnitude % 10);
        magnitude /= 10;
    } while (magnitude != 0);
    if (number < 0) {
        *cursor++ = '-';
    }
    while (count > 0) {
        *cursor++ = digits[--count];
    }
    *cursor = 0;
    return text;
}
