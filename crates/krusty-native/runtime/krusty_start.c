/* krusty native runtime: process entry, arguments and environment, and standard input.
   Hand-written freestanding C; build.rs compiles it into the runtime. */
#include "krusty_internal.h"

void kt_program_entry(void);

/* The startup ABI supplies a NUL-terminated UTF-8 argument vector and environment. */
bool kt_loader_started;

static kt_int kt_argc;
static char **kt_argv;
static char **kt_envp;

#if !defined(__linux__)
__attribute__((noreturn)) static void kt_run_program(kt_int argc, char **argv, char **envp) {
    kt_argc = argc;
    kt_argv = argv;
    kt_envp = envp;
    kt_os_thread_begin();
    kt_box_caches_fill();
    kt_program_entry();
    kt_sys_exit(0);
}

#endif

#if defined(__APPLE__)

/* dyld calls the LC_MAIN entry with the C main arguments. */
__attribute__((noreturn)) void kt_process_start(int argc, char **argv, char **envp) {
    kt_run_program(argc, argv, envp);
}

#elif defined(_WIN32)

#include "krusty_windows_start.h"

#else

/* The auxiliary vector follows the environment; `AT_BASE` is the loader's load address, present
   only when the kernel ran an interpreter first. That loader has set the thread pointer up for the
   C library. */
static void kt_detect_loader(void) {
    char **cursor = kt_envp;
    while (*cursor != NULL) {
        cursor++;
    }
    for (const unsigned long *entry = (const unsigned long *)(cursor + 1); entry[0] != 0;
         entry += 2) {
        if (entry[0] == 7 /* AT_BASE */ && entry[1] != 0) {
            kt_loader_started = true;
            return;
        }
    }
}

#if defined(__linux__)

/* The kernel maps a small shared library, the vDSO, into every process and passes its address in the
   auxiliary vector. Its `clock_gettime` reads the clock from memory the kernel keeps current, so a
   timestamp costs a few dozen instructions instead of a system call. A static program has no
   dynamic loader to find it, so the runtime reads the library's symbol table itself. Anything
   unexpected in that table leaves the system call in place, which gives the same answer. */
#define KT_AT_NULL 0
#define KT_AT_SYSINFO_EHDR 33
#define KT_PT_LOAD 1
#define KT_PT_DYNAMIC 2
#define KT_DT_NULL 0
#define KT_DT_HASH 4
#define KT_DT_STRTAB 5
#define KT_DT_SYMTAB 6

typedef struct {
    unsigned char ident[16];
    uint16_t type, machine;
    uint32_t version;
    uint64_t entry, program_header_offset, section_header_offset;
    uint32_t flags;
    uint16_t header_size, program_header_size, program_header_count;
    uint16_t section_header_size, section_header_count, section_name_index;
} KElfHeader;

typedef struct {
    uint32_t type, flags;
    uint64_t offset, virtual_address, physical_address, file_size, memory_size, alignment;
} KElfProgramHeader;

typedef struct {
    int64_t tag;
    uint64_t value;
} KElfDynamic;

typedef struct {
    uint32_t name;
    unsigned char info, other;
    uint16_t section;
    uint64_t value, size;
} KElfSymbol;

typedef long (*KClockGettime)(long clock, long *time);
static KClockGettime kt_vdso_clock_gettime;

static int kt_same_text(const char *a, const char *b) {
    while (*a != '\0' && *a == *b) {
        a++;
        b++;
    }
    return *a == *b;
}

/* The vDSO's function is named by the architecture's ABI: the kernel exports `__vdso_clock_gettime`
   on x86-64 and riscv, and `__kernel_clock_gettime` on aarch64. */
#if defined(__aarch64__)
#define KT_VDSO_CLOCK_GETTIME "__kernel_clock_gettime"
#else
#define KT_VDSO_CLOCK_GETTIME "__vdso_clock_gettime"
#endif

/* Look the vDSO up from the auxiliary vector that follows `envp`, and use its clock from here on.
   Answers whether it found one. The process entry calls it once, before any thread exists. */
int kt_vdso_clock_init(char **envp) {
    char **end = envp;
    while (*end != NULL) {
        end++;
    }
    uintptr_t base = 0;
    for (const uint64_t *entry = (const uint64_t *)(end + 1); entry[0] != KT_AT_NULL; entry += 2) {
        if (entry[0] == KT_AT_SYSINFO_EHDR) {
            base = (uintptr_t)entry[1];
        }
    }
    if (base == 0) {
        return 0;
    }
    const KElfHeader *header = (const KElfHeader *)base;
    if (header->ident[0] != 0x7f || header->ident[1] != 'E' || header->ident[2] != 'L' ||
        header->ident[3] != 'F' || header->ident[4] != 2 /* 64-bit */) {
        return 0;
    }
    const KElfProgramHeader *programs =
        (const KElfProgramHeader *)(base + header->program_header_offset);
    /* Addresses in the tables are relative to the first loadable segment's virtual address. */
    uintptr_t bias = 0;
    int found_load = 0;
    const KElfDynamic *dynamic = NULL;
    for (uint16_t at = 0; at < header->program_header_count; at++) {
        if (programs[at].type == KT_PT_LOAD && !found_load) {
            bias = base + programs[at].offset - programs[at].virtual_address;
            found_load = 1;
        } else if (programs[at].type == KT_PT_DYNAMIC) {
            dynamic = (const KElfDynamic *)(base + programs[at].offset);
        }
    }
    if (!found_load || dynamic == NULL) {
        return 0;
    }
    const uint32_t *hash = NULL;
    const char *strings = NULL;
    const KElfSymbol *symbols = NULL;
    for (const KElfDynamic *entry = dynamic; entry->tag != KT_DT_NULL; entry++) {
        if (entry->tag == KT_DT_HASH) {
            hash = (const uint32_t *)(bias + entry->value);
        } else if (entry->tag == KT_DT_STRTAB) {
            strings = (const char *)(bias + entry->value);
        } else if (entry->tag == KT_DT_SYMTAB) {
            symbols = (const KElfSymbol *)(bias + entry->value);
        }
    }
    /* The classic hash table's second word is the symbol count. A vDSO built with only the GNU
       hash has no such word, and keeps the system call. */
    if (hash == NULL || strings == NULL || symbols == NULL) {
        return 0;
    }
    for (uint32_t at = 0; at < hash[1]; at++) {
        /* A defined function: symbol type FUNC in the low nibble of `info`, in some section. */
        if ((symbols[at].info & 0xf) == 2 && symbols[at].section != 0 &&
            kt_same_text(strings + symbols[at].name, KT_VDSO_CLOCK_GETTIME)) {
            kt_vdso_clock_gettime = (KClockGettime)(bias + symbols[at].value);
            return 1;
        }
    }
    return 0;
}

long kt_sys_clock_gettime(long clock, long *time) {
    if (kt_vdso_clock_gettime != NULL) {
        return kt_vdso_clock_gettime(clock, time);
    }
    return kt_syscall(KT_SYS_CLOCK_GETTIME, clock, (long)time, 0, 0, 0, 0);
}

#endif

/* On Linux every supported architecture starts with argc, argv, and envp on the kernel stack. */
__attribute__((noreturn, used)) void kt_process_start(long *initial_stack) {
    kt_argc = (kt_int)initial_stack[0];
    kt_argv = (char **)(initial_stack + 1);
    kt_envp = kt_argv + kt_argc + 1;
    kt_detect_loader();
    kt_vdso_clock_init(kt_envp);
    kt_os_thread_begin();
    kt_box_caches_fill();
    kt_program_entry();
    kt_exit_process(0);
}

#if defined(__x86_64__)
__asm__(".globl _start\n"
        "_start:\n"
        "  xorl %ebp, %ebp\n"
        "  movq %rsp, %rdi\n"
        "  andq $-16, %rsp\n"
        "  call kt_process_start\n");
#elif defined(__aarch64__)
__asm__(".globl _start\n"
        "_start:\n"
        "  mov x29, #0\n"
        "  mov x30, #0\n"
        "  mov x0, sp\n"
        "  bl kt_process_start\n");
#elif defined(__riscv) && __riscv_xlen == 64
__asm__(".globl _start\n"
        "_start:\n"
        "  li s0, 0\n"
        "  li ra, 0\n"
        "  mv a0, sp\n"
        "  call kt_process_start\n");
#else
#error "krusty native: unsupported architecture"
#endif

#endif /* process entry ABI */

char **kt_process_environment(void) { return kt_envp; }

#if defined(__linux__)
void exit(int status);

__attribute__((noreturn)) void kt_exit_process(int status) {
    /* Like a direct C call: `exit` runs C code, and a handler registered with `atexit` may enter
       Kotlin again, which needs the thread out of the running state. A program that never started
       the Kotlin runtime has no running thread to release. */
    if (kt_running != NULL) {
        kt_native_enter();
    }
    exit(status);
    __builtin_unreachable();
}
#else
__attribute__((noreturn)) void kt_exit_process(int status) { kt_sys_exit(status); }
#endif

/* A program with no POSIX layer keeps no per-thread state of its own; the layer, when a static
   program links it, replaces these with the strong definitions that do. */
__attribute__((weak)) void kt_os_thread_begin(void) {}
__attribute__((weak)) void kt_os_thread_end(void) {}

/* ---- text from outside ------------------------------------------------------------------------

   An argument or a line of input is bytes the program did not write, and a `String` must hold
   well-formed UTF-8: every walk over one trusts it. Each maximal ill-formed subpart becomes U+FFFD,
   which is what the JVM's decoder and Kotlin/Native's `decodeToString` both answer. */

/* The length of the well-formed sequence at `bytes[0]`, or 0 when it is ill-formed. On 0, `*bad` is
   how many bytes the ill-formed subpart spans, each later one a continuation the lead allowed. */
static size_t kt_utf8_sequence(const unsigned char *bytes, size_t available, size_t *bad) {
    unsigned char lead = bytes[0];
    *bad = 1;
    if (lead < 0x80) {
        return 1;
    }
    size_t length;
    unsigned char low = 0x80, high = 0xBF;
    if (lead >= 0xC2 && lead <= 0xDF) {
        length = 2;
    } else if (lead >= 0xE0 && lead <= 0xEF) {
        length = 3;
        /* No overlong forms, and no surrogates: those are UTF-16's, never text. */
        if (lead == 0xE0) {
            low = 0xA0;
        } else if (lead == 0xED) {
            high = 0x9F;
        }
    } else if (lead >= 0xF0 && lead <= 0xF4) {
        length = 4;
        if (lead == 0xF0) {
            low = 0x90;
        } else if (lead == 0xF4) {
            high = 0x8F;
        }
    } else {
        return 0;
    }
    for (size_t index = 1; index < length; index++) {
        if (index >= available) {
            return 0;
        }
        unsigned char next = bytes[index];
        if (next < low || next > high) {
            return 0;
        }
        low = 0x80;
        high = 0xBF;
        *bad = index + 1;
    }
    return length;
}

/* A `String` holding `bytes` decoded as UTF-8. */
static KRef kt_string_decoded(const char *bytes, size_t length) {
    const unsigned char *in = (const unsigned char *)bytes;
    size_t decoded = 0;
    for (size_t at = 0; at < length;) {
        size_t bad;
        size_t step = kt_utf8_sequence(in + at, length - at, &bad);
        decoded += step != 0 ? step : 3;
        at += step != 0 ? step : bad;
    }
    if (decoded > 0x7FFFFFFF) {
        kt_fail_oom();
    }
    KByteArray *storage = kt_bytes_new((kt_int)decoded);
    char *out = kt_bytes_of(storage);
    size_t written = 0;
    for (size_t at = 0; at < length;) {
        size_t bad;
        size_t step = kt_utf8_sequence(in + at, length - at, &bad);
        if (step != 0) {
            memcpy(out + written, in + at, step);
            written += step;
            at += step;
        } else {
            out[written++] = (char)0xEF;
            out[written++] = (char)0xBF;
            out[written++] = (char)0xBD;
            at += bad;
        }
    }
    return kt_string_of((KRef)storage, out, (kt_int)decoded);
}

/* `ByteArray.decodeToString` for the range `start until start + size`, which the standard library has
   already checked against the array. Ill-formed bytes become U+FFFD like any other outside text. */
KRef Kotlin_ByteArray_unsafeStringFromUtf8(KRef array, kt_int start, kt_int size) {
    const char *elements = (const char *)((unsigned char *)(KArray *)array + sizeof(KArray));
    return kt_string_decoded(elements + start, (size_t)size);
}

/* `String.encodeToByteArray` for the UTF-16 range `start until start + size`, which the standard
   library has already checked against the string: the UTF-8 bytes of that slice. A string keeps a
   lone surrogate as the three bytes `ED A0..BF xx`; text cannot hold one, so it becomes U+FFFD, or
   `?` where the program takes the JVM's behaviour (`KT_LIBRARY_ENCODES_LONE_SURROGATE_AS_REPLACEMENT`
   is off). */
KRef Kotlin_String_unsafeStringToUtf8(KRef text, kt_int start, kt_int size) {
    KRef slice = kt_string_substring(text, start, start + size);
    kt_int byte_length = 0;
    KRef storage = NULL;
    const unsigned char *bytes = (const unsigned char *)kt_render(slice, &byte_length, &storage);
    KRef array = kt_array_new(&kt_type_byte_array, byte_length);
    unsigned char *out = (unsigned char *)(KArray *)array + sizeof(KArray);
    const kt_boolean replacement = kt_library_quirk(KT_LIBRARY_ENCODES_LONE_SURROGATE_AS_REPLACEMENT);
    kt_int written = 0;
    for (kt_int at = 0; at < byte_length;) {
        if (bytes[at] == 0xED && at + 2 < byte_length && bytes[at + 1] >= 0xA0) {
            if (replacement) {
                out[written++] = 0xEF;
                out[written++] = 0xBF;
                out[written++] = 0xBD;
            } else {
                out[written++] = '?';
            }
            at += 3;
        } else {
            out[written++] = bytes[at++];
        }
    }
    if (written != byte_length) {
        KRef shorter = kt_array_new(&kt_type_byte_array, written);
        memcpy((unsigned char *)(KArray *)shorter + sizeof(KArray), out, (size_t)written);
        return shorter;
    }
    return array;
}

/* `ThrowCharacterCodingException`, which the standard library exports to the runtime
   (`@ExportForCppRuntime`) and which overrides this default; it throws the `CharacterCodingException`
   a strict decode raises. A program that never decodes strictly carries only this stand-in. */
__attribute__((weak)) void ThrowCharacterCodingException(void) {
    KT_SYS_FAIL("krusty: CharacterCodingException is not linked\n");
}

/* `String.encodeToByteArray(throwOnInvalidSequence = true)` over the same range: the same encoding,
   except that a lone surrogate raises instead of becoming U+FFFD. */
KRef Kotlin_String_unsafeStringToUtf8OrThrow(KRef text, kt_int start, kt_int size) {
    KRef slice = kt_string_substring(text, start, start + size);
    kt_int byte_length = 0;
    KRef storage = NULL;
    const unsigned char *bytes = (const unsigned char *)kt_render(slice, &byte_length, &storage);
    for (kt_int at = 0; at + 2 < byte_length; at++) {
        if (bytes[at] == 0xED && bytes[at + 1] >= 0xA0 && (bytes[at + 2] & 0xC0) == 0x80) {
            ThrowCharacterCodingException();
            return NULL;
        }
    }
    return Kotlin_String_unsafeStringToUtf8(text, start, size);
}

/* `ByteArray.decodeToString(throwOnInvalidSequence = true)` over `start until start + size`: the
   same decode, except that bytes no UTF-8 sequence holds raise instead of becoming U+FFFD. */
KRef Kotlin_ByteArray_unsafeStringFromUtf8OrThrow(KRef array, kt_int start, kt_int size) {
    const unsigned char *elements =
        (const unsigned char *)((unsigned char *)(KArray *)array + sizeof(KArray)) + start;
    for (size_t at = 0; at < (size_t)size;) {
        size_t bad;
        size_t step = kt_utf8_sequence(elements + at, (size_t)size - at, &bad);
        if (step == 0) {
            ThrowCharacterCodingException();
            return NULL;
        }
        at += step;
    }
    return kt_string_decoded((const char *)elements, (size_t)size);
}

static size_t kt_c_length(const char *text) {
    size_t length = 0;
    while (text[length] != '\0') {
        length++;
    }
    return length;
}

/* ---- arguments --------------------------------------------------------------------------------- */

KRef kt_program_arguments(void) {
    /* Kotlin's `args` excludes the program's own name, which the kernel passes as `argv[0]`. */
    kt_int count = kt_argc > 0 ? kt_argc - 1 : 0;
    KRef array = kt_array_new(&kt_type_array, count);
    for (kt_int index = 0; index < count; index++) {
        const char *argument = kt_argv[index + 1];
        /* `array` is live in this frame across the allocation, which is what roots it. */
        KRef text = kt_string_decoded(argument, kt_c_length(argument));
        kt_elements_of(array)[index] = text;
    }
    return array;
}

/* ---- standard input ----------------------------------------------------------------------------

   One buffer, refilled by `read(2)`, so a line costs a system call per buffer rather than per byte.
   Nothing else in the process reads descriptor 0 through the runtime, which is what makes holding
   bytes past the line just returned safe. */

#define KT_STDIN_BUFFER 4096
static char kt_stdin_buffer[KT_STDIN_BUFFER];
static size_t kt_stdin_start;
static size_t kt_stdin_end;
static bool kt_stdin_ended;

static bool kt_stdin_fill(void) {
    while (!kt_stdin_ended) {
        intptr_t got = kt_sys_read(0, kt_stdin_buffer, KT_STDIN_BUFFER);
        if (got == -KT_EINTR) {
            continue;
        }
        if (got <= 0) {
            /* End of input, or an error, which Kotlin's console treats the same way: there is no
               more to read. */
            kt_stdin_ended = true;
            return false;
        }
        kt_stdin_start = 0;
        kt_stdin_end = (size_t)got;
        return true;
    }
    return false;
}

/* A line accumulated across refills: the line may be longer than the buffer. Mapped rather than
   allocated on the heap, because it is scratch that never becomes a Kotlin value itself. */
static char *kt_line;
static size_t kt_line_length;
static size_t kt_line_capacity;

static void kt_line_append(const char *bytes, size_t length) {
    if (kt_line_length + length > kt_line_capacity) {
        size_t grown = kt_line_capacity == 0 ? KT_STDIN_BUFFER : kt_line_capacity;
        while (grown < kt_line_length + length) {
            grown *= 2;
        }
        char *replacement = (char *)kt_map(grown);
        if (kt_line != NULL) {
            memcpy(replacement, kt_line, kt_line_length);
            kt_unmap(kt_line, kt_line_capacity);
        }
        kt_line = replacement;
        kt_line_capacity = grown;
    }
    memcpy(kt_line + kt_line_length, bytes, length);
    kt_line_length += length;
}

/* `Platform_getAvailableProcessorsEnv`: the value of KOTLIN_NATIVE_AVAILABLE_PROCESSORS, which the
   stdlib reads before it asks the system, or null where the variable is not set. */
KRef kt_platform_available_processors_env(void) {
    static const char name[] = "KOTLIN_NATIVE_AVAILABLE_PROCESSORS";
    if (kt_envp == NULL) {
        return NULL;
    }
    for (char **entry = kt_envp; *entry != NULL; entry++) {
        const char *at = *entry;
        size_t matched = 0;
        while (matched < sizeof name - 1 && at[matched] == name[matched]) {
            matched++;
        }
        if (matched == sizeof name - 1 && at[matched] == '=') {
            const char *value = at + matched + 1;
            return kt_string_decoded(value, kt_c_length(value));
        }
    }
    return NULL;
}

KRef kt_read_line(void) {
    kt_line_length = 0;
    bool read_any = false;
    for (;;) {
        if (kt_stdin_start == kt_stdin_end && !kt_stdin_fill()) {
            if (!read_any) {
                return NULL;
            }
            break;
        }
        read_any = true;
        const char *from = kt_stdin_buffer + kt_stdin_start;
        size_t available = kt_stdin_end - kt_stdin_start;
        size_t newline = 0;
        while (newline < available && from[newline] != '\n') {
            newline++;
        }
        kt_line_append(from, newline);
        if (newline < available) {
            kt_stdin_start += newline + 1;
            /* `\r\n` ends a line as `\n` does; a `\r` anywhere else is the line's own. */
            if (kt_line_length > 0 && kt_line[kt_line_length - 1] == '\r') {
                kt_line_length--;
            }
            break;
        }
        kt_stdin_start = kt_stdin_end;
    }
    return kt_string_decoded(kt_line, kt_line_length);
}

KRef kt_read_line_or_throw(void) {
    KRef line = kt_read_line();
    if (line == NULL) {
        kt_throw(kt_throwable_new(&kt_type_read_after_eof_exception,
                                  kt_string_utf8("EOF has already been reached", 28)));
    }
    return line;
}
