/* Exercise the Windows stream split and chunk boundaries with deterministic API responses. */
#include <assert.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define __declspec(attribute)
#include "krusty_windows_sys.h"

static const char emoji[] = "\xf0\x9f\x98\x80";
static const uint16_t high = 0xd83d, low = 0xde00;
static int console = 1;
static int reads, writes, file_reads, file_writes;

void *GetStdHandle(uint32_t identifier) { return (void *)(uintptr_t)identifier; }

uint32_t GetLastError(void) { return 0; }

int32_t GetConsoleMode(void *handle, uint32_t *mode) {
    (void)handle;
    *mode = 0;
    return console;
}

int32_t ReadConsoleW(void *handle, uint16_t *units, uint32_t size,
                     uint32_t *read, void *control) {
    assert((uintptr_t)handle == (uint32_t)-10 && size >= 2 && control == NULL);
    switch (reads++) {
    case 0:
        units[0] = high;
        *read = 1;
        break;
    case 1:
        units[0] = low;
        units[1] = '\n';
        *read = 2;
        break;
    default:
        *read = 0;
        break;
    }
    return 1;
}

int32_t WriteConsoleW(void *handle, const uint16_t *units, uint32_t size,
                      uint32_t *written, void *reserved) {
    assert((uintptr_t)handle == (uint32_t)-11 && reserved == NULL);
    switch (writes++) {
    case 0:
        assert(size == 127);
        for (size_t index = 0; index < size; ++index)
            assert(units[index] == 'a');
        *written = 60;
        break;
    case 1:
        assert(size == 67);
        for (size_t index = 0; index < size; ++index)
            assert(units[index] == 'a');
        *written = size;
        break;
    default:
        assert(size == 2 && units[0] == high && units[1] == low);
        *written = size;
        break;
    }
    return 1;
}

int32_t MultiByteToWideChar(uint32_t code_page, uint32_t flags, const char *source,
                            int32_t length, uint16_t *out, int32_t capacity) {
    assert(code_page == 65001 && flags == 0 && capacity >= 127);
    if (length == 4 && !memcmp(source, emoji, 4)) {
        out[0] = high;
        out[1] = low;
        return 2;
    }
    assert(length == 127);
    for (int32_t index = 0; index < length; ++index) {
        assert(source[index] == 'a');
        out[index] = 'a';
    }
    return length;
}

int32_t WideCharToMultiByte(uint32_t code_page, uint32_t flags, const uint16_t *source,
                            int32_t length, char *out, int32_t capacity,
                            const char *replacement, int32_t *used_replacement) {
    assert(code_page == 65001 && flags == 0 && capacity >= 5);
    assert(replacement == NULL && used_replacement == NULL);
    assert(length == 3 && source[0] == high && source[1] == low && source[2] == '\n');
    memcpy(out, emoji, 4);
    out[4] = '\n';
    return 5;
}

int32_t ReadFile(void *handle, void *bytes, uint32_t size, uint32_t *read, void *overlapped) {
    assert((uintptr_t)handle == (uint32_t)-10 && size >= 4 && overlapped == NULL);
    file_reads++;
    memcpy(bytes, emoji, 4);
    *read = 4;
    return 1;
}

int32_t WriteFile(void *handle, const void *bytes, uint32_t size, uint32_t *written,
                   void *overlapped) {
    assert((uintptr_t)handle == (uint32_t)-11 && overlapped == NULL);
    assert(size == 4 && !memcmp(bytes, emoji, 4));
    file_writes++;
    *written = size;
    return 1;
}

int main(void) {
    char output[131];
    memset(output, 'a', 127);
    memcpy(output + 127, emoji, 4);
    kt_sys_write(1, output, sizeof(output));
    assert(writes == 3 && file_writes == 0);

    char input[5];
    assert(kt_sys_read(0, input, 2) == 2);
    assert(kt_sys_read(0, input + 2, 2) == 2);
    assert(kt_sys_read(0, input + 4, 1) == 1);
    assert(!memcmp(input, emoji, 4) && input[4] == '\n');
    assert(kt_sys_read(0, input, sizeof(input)) == 0);
    assert(reads == 3 && file_reads == 0);

    console = 0;
    assert(kt_sys_read(0, input, sizeof(input)) == 4 && !memcmp(input, emoji, 4));
    kt_sys_write(1, emoji, 4);
    assert(reads == 3 && writes == 3 && file_reads == 1 && file_writes == 1);
}
