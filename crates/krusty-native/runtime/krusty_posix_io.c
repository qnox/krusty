/* krusty native runtime, POSIX layer: files. Descriptors, `stat`, directories, and a minimal
   `stdio`. Hand-written freestanding C; see krusty_posix.h. */
#include "krusty_posix.h"

/* ---- descriptors ------------------------------------------------------------------------------- */

int openat(int directory, const char *path, int flags, ...) {
    long mode = 0;
    if ((flags & KT_O_CREAT) != 0) {
        va_list rest;
        va_start(rest, flags);
        mode = va_arg(rest, int);
        va_end(rest);
    }
    return (int)kt_posix_result(kt_syscall(KT_SYS_OPENAT, directory, (long)path, flags, mode, 0, 0));
}

int open(const char *path, int flags, ...) {
    long mode = 0;
    if ((flags & KT_O_CREAT) != 0) {
        va_list rest;
        va_start(rest, flags);
        mode = va_arg(rest, int);
        va_end(rest);
    }
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_OPENAT, KT_AT_FDCWD, (long)path, flags, mode, 0, 0));
}

long read(int fd, void *bytes, size_t length) {
    return kt_posix_result(kt_syscall(KT_SYS_READ, fd, (long)bytes, (long)length, 0, 0, 0));
}

long write(int fd, const void *bytes, size_t length) {
    return kt_posix_result(kt_syscall(KT_SYS_WRITE, fd, (long)bytes, (long)length, 0, 0, 0));
}

int close(int fd) { return (int)kt_posix_result(kt_syscall(KT_SYS_CLOSE, fd, 0, 0, 0, 0, 0)); }

long lseek(int fd, long offset, int whence) {
    return kt_posix_result(kt_syscall(KT_SYS_LSEEK, fd, offset, whence, 0, 0, 0));
}

/* A command's argument is absent, an int, or a pointer, and is read as exactly that: a caller of
   `F_GETFD` passes nothing, and a variadic argument that was never passed cannot be read. A
   command the layer does not know is EINVAL, as the kernel answers one it does not know, rather
   than an argument read at a guessed type. `struct flock` is the kernel's on every supported
   target, so a lock command's pointer passes through. */
int fcntl(int fd, int command, ...) {
    long argument = 0;
    va_list rest;
    va_start(rest, command);
    switch (command) {
    case KT_F_GETFD:
    case KT_F_GETFL:
    case KT_F_GETOWN:
        break;
    case KT_F_DUPFD:
    case KT_F_DUPFD_CLOEXEC:
    case KT_F_SETFD:
    case KT_F_SETFL:
    case KT_F_SETOWN:
        argument = va_arg(rest, int);
        break;
    case KT_F_GETLK:
    case KT_F_SETLK:
    case KT_F_SETLKW:
        argument = (long)va_arg(rest, void *);
        break;
    default:
        va_end(rest);
        *__errno_location() = KT_EINVAL;
        return -1;
    }
    va_end(rest);
    return (int)kt_posix_result(kt_syscall(KT_SYS_FCNTL, fd, command, argument, 0, 0, 0));
}

int pipe2(int fds[2], int flags) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_PIPE2, (long)fds, flags, 0, 0, 0, 0));
}

int pipe(int fds[2]) { return pipe2(fds, 0); }

int unlink(const char *path) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_UNLINKAT, KT_AT_FDCWD, (long)path, 0, 0, 0, 0));
}

/* `remove` is `unlink` for a file and `rmdir` for a directory, which `unlink` reports as EISDIR. */
int remove(const char *path) {
    long answer =
        kt_syscall(KT_SYS_UNLINKAT, KT_AT_FDCWD, (long)path, 0, 0, 0, 0);
    if (answer == -KT_EISDIR) {
        answer = kt_syscall(KT_SYS_UNLINKAT, KT_AT_FDCWD, (long)path, KT_AT_REMOVEDIR, 0, 0, 0);
    }
    return (int)kt_posix_result(answer);
}

/* The kernel's `renameat2` with no flags is `rename`; it is the one rename every supported target's
   table has. */
int rename(const char *from, const char *to) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_RENAMEAT2, KT_AT_FDCWD, (long)from, KT_AT_FDCWD, (long)to, 0, 0));
}

int access(const char *path, int mode) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_FACCESSAT, KT_AT_FDCWD, (long)path, mode, 0, 0, 0));
}

int rmdir(const char *path) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_UNLINKAT, KT_AT_FDCWD, (long)path, KT_AT_REMOVEDIR, 0, 0, 0));
}

int mkdir(const char *path, unsigned mode) {
    return (int)kt_posix_result(kt_syscall(KT_SYS_MKDIRAT, KT_AT_FDCWD, (long)path, mode, 0, 0, 0));
}

/* ---- stat ---------------------------------------------------------------------------------------

   On each supported target, glibc's `struct stat` is the kernel's (`newfstatat` fills the 144-byte
   x86_64 layout there and the 128-byte generic one on aarch64 and riscv64), so the caller's buffer
   goes to the kernel as it is. */

int fstatat(int directory, const char *path, void *status, int flags) {
    return (int)kt_posix_result(
        kt_syscall(KT_SYS_NEWFSTATAT, directory, (long)path, (long)status, flags, 0, 0));
}

int stat(const char *path, void *status) { return fstatat(KT_AT_FDCWD, path, status, 0); }

int lstat(const char *path, void *status) {
    return fstatat(KT_AT_FDCWD, path, status, KT_AT_SYMLINK_NOFOLLOW);
}

int fstat(int fd, void *status) { return fstatat(fd, "", status, KT_AT_EMPTY_PATH); }

/* ---- directories --------------------------------------------------------------------------------

   On a 64-bit target glibc's `struct dirent` is the kernel's `linux_dirent64` (inode, offset,
   record length, type, then the NUL-terminated name), so `readdir` answers a pointer straight into
   the buffer `getdents64` filled, as glibc does. */

#define KT_DIRECTORY_BUFFER 32768

typedef struct {
    int fd;
    size_t at;
    size_t end;
    char entries[KT_DIRECTORY_BUFFER] __attribute__((aligned(8)));
} KDirectory;

KDirectory *fdopendir(int fd) {
    KDirectory *directory = (KDirectory *)kt_map(sizeof(KDirectory));
    directory->fd = fd;
    return directory;
}

KDirectory *opendir(const char *path) {
    int fd = open(path, KT_O_RDONLY | KT_O_DIRECTORY | KT_O_CLOEXEC);
    return fd < 0 ? NULL : fdopendir(fd);
}

void *readdir(KDirectory *directory) {
    if (directory->at >= directory->end) {
        long filled = kt_syscall(KT_SYS_GETDENTS64, directory->fd, (long)directory->entries,
                                 KT_DIRECTORY_BUFFER, 0, 0, 0);
        if (filled <= 0) {
            /* The end, with errno untouched, or a failure, with it set. */
            kt_posix_result(filled);
            return NULL;
        }
        directory->at = 0;
        directory->end = (size_t)filled;
    }
    char *entry = directory->entries + directory->at;
    /* d_reclen: after the 8-byte inode and 8-byte offset. */
    directory->at += *(unsigned short *)(entry + 16);
    return entry;
}

int closedir(KDirectory *directory) {
    int closed = close(directory->fd);
    kt_unmap(directory, sizeof(KDirectory));
    return closed;
}

int dirfd(KDirectory *directory) { return directory->fd; }

/* ---- stdio --------------------------------------------------------------------------------------

   Enough of it for a program that reads and writes whole files and lines: `FILE` is the layer's
   own and opaque to its callers, as glibc's is in practice. Writes go straight to the descriptor,
   so `setvbuf` and `fflush` have nothing to do; reads are buffered so that `fgets` need not read a
   byte at a time. */

#define KT_FILE_BUFFER 4096

typedef struct {
    int fd;
    bool end;
    bool failed;
    bool owned;
    size_t at;
    size_t filled;
    char buffer[KT_FILE_BUFFER];
} KFile;

static KFile kt_stdin_file = {.fd = 0};
static KFile kt_stdout_file = {.fd = 1};
static KFile kt_stderr_file = {.fd = 2};

KFile *stdin = &kt_stdin_file;
KFile *stdout = &kt_stdout_file;
KFile *stderr = &kt_stderr_file;

/* `fopen`'s mode as `open`'s flags, or -1 for a mode it does not have. */
static int kt_file_flags(const char *mode) {
    int flags;
    switch (mode[0]) {
    case 'r':
        flags = KT_O_RDONLY;
        break;
    case 'w':
        flags = KT_O_WRONLY | KT_O_CREAT | KT_O_TRUNC;
        break;
    case 'a':
        flags = KT_O_WRONLY | KT_O_CREAT | KT_O_APPEND;
        break;
    default:
        return -1;
    }
    for (const char *at = mode + 1; *at != '\0'; at++) {
        if (*at == '+') {
            flags = (flags & ~(KT_O_WRONLY | KT_O_RDONLY)) | KT_O_RDWR;
        } else if (*at == 'e') {
            flags |= KT_O_CLOEXEC;
        }
    }
    return flags;
}

KFile *fdopen(int fd, const char *mode) {
    if (kt_file_flags(mode) < 0) {
        *__errno_location() = KT_EINVAL;
        return NULL;
    }
    KFile *file = (KFile *)kt_map(sizeof(KFile));
    file->fd = fd;
    file->owned = true;
    return file;
}

KFile *fopen(const char *path, const char *mode) {
    int flags = kt_file_flags(mode);
    if (flags < 0) {
        *__errno_location() = KT_EINVAL;
        return NULL;
    }
    int fd = open(path, flags, 0666);
    if (fd < 0) {
        return NULL;
    }
    return fdopen(fd, mode);
}

int fclose(KFile *file) {
    int closed = close(file->fd);
    if (file->owned) {
        kt_unmap(file, sizeof(KFile));
    }
    return closed == 0 ? 0 : -1;
}

int fileno(KFile *file) { return file->fd; }

int feof(KFile *file) { return file->end; }

int ferror(KFile *file) { return file->failed; }

void clearerr(KFile *file) {
    file->end = false;
    file->failed = false;
}

int fflush(KFile *file) {
    (void)file;
    return 0;
}

int setvbuf(KFile *file, char *buffer, int mode, size_t size) {
    (void)file;
    (void)buffer;
    (void)mode;
    (void)size;
    return 0;
}

/* Refill an empty read buffer; false at the end or on a failure, which it records. */
static bool kt_file_fill(KFile *file) {
    if (file->at < file->filled) {
        return true;
    }
    long got;
    do {
        got = kt_syscall(KT_SYS_READ, file->fd, (long)file->buffer, KT_FILE_BUFFER, 0, 0, 0);
    } while (got == -KT_EINTR);
    if (got <= 0) {
        if (got == 0) {
            file->end = true;
        } else {
            file->failed = true;
            kt_posix_result(got);
        }
        return false;
    }
    file->at = 0;
    file->filled = (size_t)got;
    return true;
}

size_t fread(void *into, size_t size, size_t count, KFile *file) {
    size_t wanted = size * count;
    if (wanted == 0) {
        return 0;
    }
    char *bytes = (char *)into;
    size_t got = 0;
    while (got < wanted && kt_file_fill(file)) {
        size_t step = file->filled - file->at;
        if (step > wanted - got) {
            step = wanted - got;
        }
        memcpy(bytes + got, file->buffer + file->at, step);
        file->at += step;
        got += step;
    }
    return got / size;
}

size_t fwrite(const void *from, size_t size, size_t count, KFile *file) {
    size_t wanted = size * count;
    if (wanted == 0) {
        return 0;
    }
    const char *bytes = (const char *)from;
    size_t written = 0;
    while (written < wanted) {
        long step = kt_syscall(KT_SYS_WRITE, file->fd, (long)(bytes + written),
                               (long)(wanted - written), 0, 0, 0);
        if (step == -KT_EINTR) {
            continue;
        }
        if (step <= 0) {
            file->failed = true;
            kt_posix_result(step);
            break;
        }
        written += (size_t)step;
    }
    return written / size;
}

/* `whence` of `fseek` that counts from where the caller is, which is behind the descriptor by what
   the read buffer holds ahead of it. */
#define KT_SEEK_CUR 1

/* Where the caller is: the descriptor's offset less the bytes already read into the buffer but not
   yet handed out. */
long ftell(KFile *file) {
    long at = lseek(file->fd, 0, KT_SEEK_CUR);
    return at < 0 ? -1 : at - (long)(file->filled - file->at);
}

int fseek(KFile *file, long offset, int whence) {
    if (whence == KT_SEEK_CUR) {
        offset -= (long)(file->filled - file->at);
    }
    if (lseek(file->fd, offset, whence) < 0) {
        return -1;
    }
    file->at = 0;
    file->filled = 0;
    file->end = false;
    return 0;
}

int fputs(const char *text, KFile *file) {
    size_t length = 0;
    while (text[length] != '\0') {
        length++;
    }
    return fwrite(text, 1, length, file) == length ? 0 : -1;
}

int fputc(int character, KFile *file) {
    unsigned char byte = (unsigned char)character;
    return fwrite(&byte, 1, 1, file) == 1 ? byte : -1;
}

int putc(int character, KFile *file) { return fputc(character, file); }

int putchar(int character) { return fputc(character, stdout); }

int puts(const char *text) { return fputs(text, stdout) == 0 && fputc('\n', stdout) >= 0 ? 0 : -1; }

int fgetc(KFile *file) {
    if (!kt_file_fill(file)) {
        return -1;
    }
    return (unsigned char)file->buffer[file->at++];
}

int getc(KFile *file) { return fgetc(file); }

int getchar(void) { return fgetc(stdin); }

char *fgets(char *into, int size, KFile *file) {
    if (size <= 0) {
        return NULL;
    }
    int length = 0;
    while (length < size - 1) {
        int character = fgetc(file);
        if (character < 0) {
            break;
        }
        into[length++] = (char)character;
        if (character == '\n') {
            break;
        }
    }
    if (length == 0) {
        return NULL;
    }
    into[length] = '\0';
    return into;
}

/* ---- formatted output ---------------------------------------------------------------------------

   The `printf` family over one formatter. It writes each piece through a sink, so a stream, a
   buffer cut at a size (`snprintf`) and the count a call returns are the same code. Integers, characters, strings,
   pointers and `%%` follow glibc, with its flags, width, precision (also `*`) and length modifiers
   `hh h l ll z j t`. A floating-point conversion or a conversion this does not know fails the call
   with -1 and `EINVAL` before writing the piece, as glibc does for a malformed one. */

size_t strlen(const char *text);

typedef struct {
    KFile *file;
    char *buffer;
    size_t capacity;
    size_t written;
    bool failed;
} KSink;

static void kt_sink_put(KSink *sink, const char *bytes, size_t length) {
    if (length == 0) {
        return;
    }
    if (sink->file != NULL) {
        if (fwrite(bytes, 1, length, sink->file) != length) {
            sink->failed = true;
        }
    } else if (sink->buffer != NULL && sink->written < sink->capacity) {
        size_t room = sink->capacity - sink->written;
        memcpy(sink->buffer + sink->written, bytes, length < room ? length : room);
    }
    sink->written += length;
}

static void kt_sink_pad(KSink *sink, char byte, long count) {
    for (; count > 0; count--) {
        kt_sink_put(sink, &byte, 1);
    }
}

typedef struct {
    bool left;
    bool plus;
    bool space;
    bool alternate;
    bool zero;
    long width;
    long precision;
} KConversion;

/* `digits` already holds the number's digits; write sign, prefix, zeros and padding around them. */
static void kt_format_number(KSink *sink, const KConversion *conversion, const char *sign,
                             const char *prefix, const char *digits, size_t length) {
    long zeros = conversion->precision > (long)length ? conversion->precision - (long)length : 0;
    if (conversion->precision < 0 && conversion->zero && !conversion->left) {
        long fixed = (long)(strlen(sign) + strlen(prefix) + length);
        zeros = conversion->width > fixed ? conversion->width - fixed : 0;
    }
    long total = (long)(strlen(sign) + strlen(prefix) + length) + zeros;
    long padding = conversion->width > total ? conversion->width - total : 0;
    if (!conversion->left) {
        kt_sink_pad(sink, ' ', padding);
    }
    kt_sink_put(sink, sign, strlen(sign));
    kt_sink_put(sink, prefix, strlen(prefix));
    kt_sink_pad(sink, '0', zeros);
    kt_sink_put(sink, digits, length);
    if (conversion->left) {
        kt_sink_pad(sink, ' ', padding);
    }
}

static int kt_vformat(KSink *sink, const char *format, va_list arguments) {
    for (const char *at = format; *at != '\0';) {
        if (*at != '%') {
            const char *start = at;
            while (*at != '\0' && *at != '%') {
                at++;
            }
            kt_sink_put(sink, start, (size_t)(at - start));
            continue;
        }
        at++;
        KConversion conversion = {.precision = -1};
        for (bool flags = true; flags;) {
            switch (*at) {
            case '-': conversion.left = true; at++; break;
            case '+': conversion.plus = true; at++; break;
            case ' ': conversion.space = true; at++; break;
            case '#': conversion.alternate = true; at++; break;
            case '0': conversion.zero = true; at++; break;
            default: flags = false;
            }
        }
        if (*at == '*') {
            int width = va_arg(arguments, int);
            if (width < 0) {
                conversion.left = true;
                width = -width;
            }
            conversion.width = width;
            at++;
        } else {
            while (*at >= '0' && *at <= '9') {
                conversion.width = conversion.width * 10 + (*at++ - '0');
            }
        }
        if (*at == '.') {
            at++;
            conversion.precision = 0;
            if (*at == '*') {
                int precision = va_arg(arguments, int);
                conversion.precision = precision < 0 ? -1 : precision;
                at++;
            } else {
                while (*at >= '0' && *at <= '9') {
                    conversion.precision = conversion.precision * 10 + (*at++ - '0');
                }
            }
        }
        int size = 0; /* -2 hh, -1 h, 0 int, 1 long, 2 long long (also z, j, t) */
        for (bool modifiers = true; modifiers;) {
            switch (*at) {
            case 'h': size = size == -1 ? -2 : -1; at++; break;
            case 'l': size = size == 1 ? 2 : 1; at++; break;
            case 'z': case 'j': case 't': size = 2; at++; break;
            default: modifiers = false;
            }
        }
        char digits[72];
        char specifier = *at;
        if (specifier == '\0') {
            *__errno_location() = KT_EINVAL;
            return -1;
        }
        at++;
        switch (specifier) {
        case '%':
            kt_sink_put(sink, "%", 1);
            break;
        case 'c': {
            char byte = (char)va_arg(arguments, int);
            long padding = conversion.width > 1 ? conversion.width - 1 : 0;
            if (!conversion.left) {
                kt_sink_pad(sink, ' ', padding);
            }
            kt_sink_put(sink, &byte, 1);
            if (conversion.left) {
                kt_sink_pad(sink, ' ', padding);
            }
            break;
        }
        case 's': {
            const char *text = va_arg(arguments, const char *);
            if (text == NULL) {
                text = "(null)";
                if (conversion.precision >= 0 && conversion.precision < 6) {
                    text = "";
                }
            }
            size_t length = 0;
            while (text[length] != '\0' && (conversion.precision < 0 || (long)length < conversion.precision)) {
                length++;
            }
            long padding = conversion.width > (long)length ? conversion.width - (long)length : 0;
            if (!conversion.left) {
                kt_sink_pad(sink, ' ', padding);
            }
            kt_sink_put(sink, text, length);
            if (conversion.left) {
                kt_sink_pad(sink, ' ', padding);
            }
            break;
        }
        case 'd':
        case 'i': {
            long long value = size >= 2   ? va_arg(arguments, long long)
                              : size == 1 ? va_arg(arguments, long)
                                          : va_arg(arguments, int);
            if (size == -1) {
                value = (short)value;
            } else if (size == -2) {
                value = (signed char)value;
            }
            unsigned long long magnitude =
                value < 0 ? 0ull - (unsigned long long)value : (unsigned long long)value;
            size_t length = 0;
            if (magnitude != 0 || conversion.precision != 0) {
                do {
                    digits[sizeof digits - 1 - length++] = (char)('0' + magnitude % 10);
                    magnitude /= 10;
                } while (magnitude != 0);
            }
            kt_format_number(sink, &conversion,
                             value < 0 ? "-" : conversion.plus ? "+" : conversion.space ? " " : "",
                             "", digits + sizeof digits - length, length);
            break;
        }
        case 'u':
        case 'x':
        case 'X':
        case 'o':
        case 'p': {
            unsigned long long value;
            if (specifier == 'p') {
                value = (unsigned long long)(size_t)va_arg(arguments, void *);
            } else {
                value = size >= 2   ? va_arg(arguments, unsigned long long)
                        : size == 1 ? va_arg(arguments, unsigned long)
                                    : va_arg(arguments, unsigned int);
                if (size == -1) {
                    value = (unsigned short)value;
                } else if (size == -2) {
                    value = (unsigned char)value;
                }
            }
            unsigned base = specifier == 'u' ? 10 : specifier == 'o' ? 8 : 16;
            const char *alphabet = specifier == 'X' ? "0123456789ABCDEF" : "0123456789abcdef";
            size_t length = 0;
            if (specifier == 'p' && value == 0) {
                kt_format_number(sink, &conversion, "", "", "(nil)", 5);
                break;
            }
            if (value != 0 || conversion.precision != 0) {
                do {
                    digits[sizeof digits - 1 - length++] = alphabet[value % base];
                    value /= base;
                } while (value != 0);
            }
            const char *prefix = "";
            bool nonzero = length > 0 && digits[sizeof digits - length] != '0';
            if (specifier == 'p' || (conversion.alternate && specifier == 'x' && nonzero)) {
                prefix = "0x";
            } else if (conversion.alternate && specifier == 'X' && nonzero) {
                prefix = "0X";
            }
            if (conversion.alternate && specifier == 'o' && (length == 0 || digits[sizeof digits - length] != '0')) {
                digits[sizeof digits - 1 - length++] = '0';
            }
            kt_format_number(sink, &conversion, "", prefix, digits + sizeof digits - length, length);
            break;
        }
        default:
            *__errno_location() = KT_EINVAL;
            return -1;
        }
        if (sink->failed) {
            return -1;
        }
    }
    return (int)sink->written;
}

int vsnprintf(char *into, size_t size, const char *format, va_list arguments) {
    KSink sink = {.buffer = into, .capacity = size > 0 ? size - 1 : 0};
    int count = kt_vformat(&sink, format, arguments);
    if (size > 0 && into != NULL) {
        into[sink.written < sink.capacity ? sink.written : sink.capacity] = '\0';
    }
    return count;
}

int snprintf(char *into, size_t size, const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int count = vsnprintf(into, size, format, arguments);
    va_end(arguments);
    return count;
}

int vsprintf(char *into, const char *format, va_list arguments) {
    KSink sink = {.buffer = into, .capacity = (size_t)-1};
    int count = kt_vformat(&sink, format, arguments);
    into[sink.written] = '\0';
    return count;
}

int sprintf(char *into, const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int count = vsprintf(into, format, arguments);
    va_end(arguments);
    return count;
}

int vfprintf(KFile *file, const char *format, va_list arguments) {
    KSink sink = {.file = file};
    return kt_vformat(&sink, format, arguments);
}

int fprintf(KFile *file, const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int count = vfprintf(file, format, arguments);
    va_end(arguments);
    return count;
}

int vprintf(const char *format, va_list arguments) { return vfprintf(stdout, format, arguments); }

int printf(const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int count = vfprintf(stdout, format, arguments);
    va_end(arguments);
    return count;
}

/* ---- path names -------------------------------------------------------------------------------- */

/* `dirname` from <libgen.h>: the directory part of `path`, written in place, as the C library
   does. No path, or a path with no slash, is "."; a path of slashes only is "/"; trailing slashes
   do not count. */
char *dirname(char *path) {
    static char dot[] = ".";
    if (path == NULL || path[0] == 0) {
        return dot;
    }
    size_t end = strlen(path);
    while (end > 1 && path[end - 1] == '/') {
        end--;
    }
    while (end > 0 && path[end - 1] != '/') {
        end--;
    }
    if (end == 0) {
        return dot;
    }
    while (end > 1 && path[end - 1] == '/') {
        end--;
    }
    /* glibc keeps exactly two leading slashes, which POSIX leaves implementation-defined. */
    if (end == 1 && path[0] == '/' && path[1] == '/' && path[2] != '/') {
        end = 2;
    }
    path[end] = 0;
    return path;
}

#define KT_PATH_MAX 4096
#define KT_SYMLINK_LIMIT 40

/* `realpath`: the absolute, symbolic-link-free form of `path`, every component of which must
   exist. The walk keeps the answer so far in `out` and the text still to resolve in `rest`, a
   link's target being pushed in front of what remains, as glibc's own walk does; a chain of more
   than 40 links is ELOOP. A caller's own buffer is `PATH_MAX` bytes; with none, the answer is
   allocated and the caller frees it. */
char *realpath(const char *path, char *resolved) {
    if (path == NULL) {
        *__errno_location() = KT_EINVAL;
        return NULL;
    }
    if (path[0] == 0) {
        *__errno_location() = KT_ENOENT;
        return NULL;
    }
    char out[KT_PATH_MAX];
    char rest[KT_PATH_MAX];
    size_t length = 0;
    size_t pending = strlen(path);
    if (pending >= KT_PATH_MAX) {
        *__errno_location() = KT_ENAMETOOLONG;
        return NULL;
    }
    memcpy(rest, path, pending + 1);
    if (rest[0] == '/') {
        out[0] = '/';
        length = 1;
    } else {
        long got = kt_syscall(KT_SYS_GETCWD, (long)out, KT_PATH_MAX, 0, 0, 0, 0);
        if (got < 0) {
            kt_posix_result(got);
            return NULL;
        }
        length = strlen(out);
    }
    int links = 0;
    size_t at = 0;
    while (rest[at] != 0) {
        while (rest[at] == '/') {
            at++;
        }
        if (rest[at] == 0) {
            break;
        }
        size_t start = at;
        while (rest[at] != 0 && rest[at] != '/') {
            at++;
        }
        size_t part = at - start;
        if (part == 1 && rest[start] == '.') {
            continue;
        }
        if (part == 2 && rest[start] == '.' && rest[start + 1] == '.') {
            while (length > 1 && out[length - 1] != '/') {
                length--;
            }
            if (length > 1) {
                length--;
            }
            while (length > 1 && out[length - 1] == '/') {
                length--;
            }
            continue;
        }
        size_t before = length;
        if (length > 1 || out[0] != '/') {
            if (length + 1 >= KT_PATH_MAX) {
                *__errno_location() = KT_ENAMETOOLONG;
                return NULL;
            }
            out[length++] = '/';
        }
        if (length + part >= KT_PATH_MAX) {
            *__errno_location() = KT_ENAMETOOLONG;
            return NULL;
        }
        memcpy(out + length, rest + start, part);
        length += part;
        out[length] = 0;
        char target[KT_PATH_MAX];
        long linked =
            kt_syscall(KT_SYS_READLINKAT, KT_AT_FDCWD, (long)out, (long)target, KT_PATH_MAX - 1, 0, 0);
        if (linked == -KT_EINVAL) {
            /* It exists and is not a link; when the path goes on past it, even by a trailing
               slash, it has to be a directory. `O_PATH` asks no permission to read it. */
            if (rest[at] == '/') {
                long directory = kt_syscall(KT_SYS_OPENAT, KT_AT_FDCWD, (long)out,
                                            KT_O_PATH | KT_O_DIRECTORY | KT_O_CLOEXEC, 0, 0, 0);
                if (directory < 0) {
                    kt_posix_result(directory);
                    return NULL;
                }
                close((int)directory);
            }
            continue;
        }
        if (linked < 0) {
            kt_posix_result(linked);
            return NULL;
        }
        if (++links > KT_SYMLINK_LIMIT) {
            *__errno_location() = KT_ELOOP;
            return NULL;
        }
        target[linked] = 0;
        size_t tail = strlen(rest + at);
        if ((size_t)linked + tail + 1 >= KT_PATH_MAX) {
            *__errno_location() = KT_ENAMETOOLONG;
            return NULL;
        }
        memmove(rest + linked, rest + at, tail + 1);
        memcpy(rest, target, (size_t)linked);
        at = 0;
        length = before; /* a relative target resolves against the link's directory */
        if (target[0] == '/') {
            out[0] = '/';
            length = 1;
        }
    }
    if (length == 0) {
        out[length++] = '/';
    }
    out[length] = 0;
    if (resolved == NULL) {
        resolved = (char *)malloc(length + 1);
        if (resolved == NULL) {
            return NULL;
        }
    }
    memcpy(resolved, out, length + 1);
    return resolved;
}
