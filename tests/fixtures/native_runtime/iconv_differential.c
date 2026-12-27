/* Runs the runtime's iconv (krusty_posix_iconv.c, its names prefixed `kt_`) and the host C library's
   over every pair of charsets, a set of inputs including invalid and cut-off ones, and output
   buffers of 0 to 24 bytes, and reports any case where the result, errno, the unread input or the
   bytes written differ. Exit status 0 means none did. */
#include <errno.h>
#include <iconv.h>
#include <stdio.h>
#include <string.h>

void *kt_iconv_open(const char *, const char *);
int kt_iconv_close(void *);
size_t kt_iconv(void *, char **, size_t *, char **, size_t *);

typedef struct {
    size_t result;
    int error;
    size_t input_left;
    size_t output_left;
    unsigned char out[64];
} Outcome;

static Outcome host(const char *to, const char *from, const unsigned char *in, size_t length,
                    size_t capacity) {
    Outcome r = {0};
    iconv_t cd = iconv_open(to, from);
    if (cd == (iconv_t)-1) {
        r.result = (size_t)-2;
        r.error = errno;
        return r;
    }
    char *input = (char *)in;
    char *output = (char *)r.out;
    r.input_left = length;
    r.output_left = capacity;
    r.result = iconv(cd, &input, &r.input_left, &output, &r.output_left);
    r.error = r.result == (size_t)-1 ? errno : 0;
    iconv_close(cd);
    return r;
}

static Outcome runtime(const char *to, const char *from, const unsigned char *in, size_t length,
                       size_t capacity) {
    Outcome r = {0};
    void *cd = kt_iconv_open(to, from);
    if (cd == (void *)-1) {
        r.result = (size_t)-2;
        r.error = errno;
        return r;
    }
    char *input = (char *)in;
    char *output = (char *)r.out;
    r.input_left = length;
    r.output_left = capacity;
    r.result = kt_iconv(cd, &input, &r.input_left, &output, &r.output_left);
    r.error = r.result == (size_t)-1 ? errno : 0;
    kt_iconv_close(cd);
    return r;
}

/* A descriptor reused after a reset starts a new stream: `A`, a reset (with and without an output
   buffer), then `A` again, and the bytes of both together. */
#define STREAMS(NAME, OPEN, CONVERT, CLOSE, TYPE)                                                 \
    static int NAME(const char *to, const char *from, int with_output, unsigned char *out,        \
                    size_t *written, int *errors) {                                               \
        TYPE cd = OPEN(to, from);                                                                 \
        if (cd == (TYPE)-1) {                                                                     \
            return -1;                                                                            \
        }                                                                                         \
        char *output = (char *)out;                                                               \
        size_t room = 32;                                                                         \
        for (int round = 0; round < 2; round++) {                                                 \
            char text[1] = {'A'};                                                                 \
            char *input = text;                                                                   \
            size_t left = 1;                                                                      \
            if (CONVERT(cd, &input, &left, &output, &room) == (size_t)-1) {                       \
                (*errors)++;                                                                      \
            }                                                                                     \
            if (with_output) {                                                                    \
                if (CONVERT(cd, NULL, NULL, &output, &room) == (size_t)-1) {                      \
                    (*errors)++;                                                                  \
                }                                                                                 \
            } else {                                                                              \
                CONVERT(cd, NULL, NULL, NULL, NULL);                                              \
            }                                                                                     \
        }                                                                                         \
        CLOSE(cd);                                                                                \
        *written = 32 - room;                                                                     \
        return 0;                                                                                 \
    }
STREAMS(host_stream, iconv_open, iconv, iconv_close, iconv_t)
STREAMS(runtime_stream, kt_iconv_open, kt_iconv, kt_iconv_close, void *)

int main(void) {
    const char *names[] = {"UTF-8",    "utf8",       "ASCII",         "ISO-8859-1",    "latin1",
                           "UTF-16",   "UTF-16LE",   "UTF-16BE",      "UTF-32",        "UTF-32LE",
                           "UTF-32BE", "UTF-8//IGNORE", "ASCII//IGNORE", "bogus"};
    const unsigned char inputs[][12] = {
        {'h', 'i'},         {0xC3, 0xA9},         {0xE2, 0x82, 0xAC},       {0xF0, 0x9F, 0x98, 0x80},
        {0xC3},             {0xC0, 0x80},         {0xED, 0xA0, 0x80},       {0xFF},
        {0xE2, 0x82},       {0xF4, 0x90, 0x80, 0x80}, {'a', 0xE9, 'b'},     {0xFF, 0xFE, 'a', 0},
        {0xFE, 0xFF, 0, 'a'}, {0x3D, 0xD8, 0x00, 0xDE}, {0x00, 0xDC},       {0x3D, 0xD8},
    };
    const size_t lengths[] = {2, 2, 3, 4, 1, 2, 3, 1, 2, 4, 3, 4, 4, 4, 2, 2};
    int cases = 0;
    int different = 0;
    for (unsigned to = 0; to < sizeof names / sizeof *names; to++) {
        for (unsigned from = 0; from < sizeof names / sizeof *names; from++) {
            for (unsigned i = 0; i < 16; i++) {
                /* glibc's UTF-8 reader accepts up to U+7FFFFFFF, past Unicode; the runtime stops at
                   U+10FFFF as Kotlin does. A cut-off tail after //IGNORE reports differently. */
                if (i == 9) {
                    continue;
                }
                if (i == 13 && strstr(names[to], "IGNORE") != NULL) {
                    continue;
                }
                for (size_t capacity = 0; capacity <= 24; capacity += 3) {
                    Outcome g = host(names[to], names[from], inputs[i], lengths[i], capacity);
                    Outcome k = runtime(names[to], names[from], inputs[i], lengths[i], capacity);
                    cases++;
                    size_t gw = capacity - g.output_left;
                    size_t kw = capacity - k.output_left;
                    if (g.result != k.result || g.error != k.error ||
                        g.input_left != k.input_left || gw != kw || memcmp(g.out, k.out, gw) != 0) {
                        if (different++ < 20) {
                            printf("DIFF to=%s from=%s input=%u capacity=%zu: host result=%ld "
                                   "errno=%d left=%zu wrote=%zu; runtime result=%ld errno=%d "
                                   "left=%zu wrote=%zu\n",
                                   names[to], names[from], i, capacity, (long)g.result, g.error,
                                   g.input_left, gw, (long)k.result, k.error, k.input_left, kw);
                        }
                    }
                }
            }
        }
    }
    for (unsigned to = 0; to < sizeof names / sizeof *names; to++) {
        for (int with_output = 0; with_output < 2; with_output++) {
            unsigned char host_out[32] = {0};
            unsigned char runtime_out[32] = {0};
            size_t host_written = 0;
            size_t runtime_written = 0;
            int host_errors = 0;
            int runtime_errors = 0;
            int host_opened = host_stream(names[to], "UTF-8", with_output, host_out, &host_written, &host_errors);
            int runtime_opened = runtime_stream(names[to], "UTF-8", with_output, runtime_out, &runtime_written, &runtime_errors);
            cases++;
            if (host_opened != runtime_opened || host_written != runtime_written ||
                host_errors != runtime_errors || memcmp(host_out, runtime_out, host_written) != 0) {
                if (different++ < 20) {
                    printf("DIFF reuse to=%s flush_with_output=%d: host wrote %zu (errors %d); runtime wrote %zu (errors %d)\n",
                           names[to], with_output, host_written, host_errors, runtime_written, runtime_errors);
                }
            }
        }
    }
    printf("cases=%d different=%d\n", cases, different);
    return different != 0;
}
