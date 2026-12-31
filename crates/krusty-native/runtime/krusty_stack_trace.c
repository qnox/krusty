/* Stack traces: what Kotlin/Native's runtime gives `Throwable`. A throwable carries the return
   addresses of the frames it was constructed in, as a `NativePtrArray`, and decodes them to text
   on first use. The standard library's `dumpStackTrace` reads both through the entries below.

   There is no unwinder (docs/NATIVE.md), so the walk follows the frame-pointer chain: generated
   code and the runtime both keep one (`preserve_frame_pointers`, `-fno-omit-frame-pointer`), and the
   chain is bounded by the stack the thread was started on, so a frame pointer that a foreign frame
   used for something else ends the walk instead of faulting. */

#include "krusty_internal.h"
#include "krusty_rt.h"

/* A throwable made deep in a runaway recursion must not allocate a stack's worth of addresses. */
#define KT_STACK_FRAMES_MAX 8192

/* Where a frame keeps its caller's frame pointer and its own return address, relative to the frame
   pointer. RISC-V stores them below it. */
#if defined(__riscv)
#define KT_FRAME_NEXT (-2)
#define KT_FRAME_RETURN (-1)
#else
#define KT_FRAME_NEXT 0
#define KT_FRAME_RETURN 1
#endif

/* Walk the frames above the one `frame` points at, dropping `skip` of them, and write each return
   address to `out` when there is somewhere to write. Answers how many frames there are. */
static kt_int kt_walk_frames(uintptr_t *frame, kt_int skip, uintptr_t *out) {
    uintptr_t bottom = kt_threads_running_bottom();
    kt_int count = 0;
    while (count < KT_STACK_FRAMES_MAX && frame != NULL &&
           (uintptr_t)frame % sizeof(void *) == 0 && (uintptr_t)frame < bottom) {
        uintptr_t address = frame[KT_FRAME_RETURN];
        uintptr_t *next = (uintptr_t *)frame[KT_FRAME_NEXT];
        if (address == 0) {
            break;
        }
        if (skip > 0) {
            skip--;
        } else {
            if (out != NULL) {
                out[count] = address;
            }
            count++;
        }
        if (next <= frame) {
            break;
        }
        frame = next;
    }
    return count;
}

/* The first frame is this function's, whose return address is the first one the caller owns. */
__attribute__((noinline)) KRef kt_stack_capture(kt_int skip) {
    uintptr_t *frame = (uintptr_t *)__builtin_frame_address(0);
    kt_int count = kt_walk_frames(frame, skip, NULL);
    KRef trace = kt_array_new(&kt_type_native_ptr_array, count);
    kt_walk_frames(frame, skip, (uintptr_t *)((uint8_t *)trace + sizeof(KArray)));
    return trace;
}

/* `Throwable`'s `getCurrentStackTrace()`: the frames above the caller's. */
__attribute__((noinline)) KRef Kotlin_getCurrentStackTrace(void) { return kt_stack_capture(1); }

kt_int Kotlin_NativePtrArray_getArrayLength(KRef array) { return ((KArray *)array)->length; }

static uintptr_t *kt_native_ptr_slot(KRef array, kt_int index) {
    if (index < 0 || index >= ((KArray *)array)->length) {
        kt_throw(kt_throwable_new(&kt_type_array_index_out_of_bounds_exception, NULL));
        return NULL;
    }
    return (uintptr_t *)((uint8_t *)array + sizeof(KArray)) + index;
}

void *Kotlin_NativePtrArray_get(KRef array, kt_int index) {
    uintptr_t *slot = kt_native_ptr_slot(array, index);
    return slot == NULL ? NULL : (void *)*slot;
}

void Kotlin_NativePtrArray_set(KRef array, kt_int index, void *address) {
    uintptr_t *slot = kt_native_ptr_slot(array, index);
    if (slot != NULL) {
        *slot = (uintptr_t)address;
    }
}

/* One frame as text: its address, which is all a program without a symbol table can say of it. */
static KRef kt_frame_text(uintptr_t address) {
    kt_int length = (kt_int)(2 + 2 * sizeof(uintptr_t));
    KByteArray *storage = kt_bytes_new(length);
    char *text = kt_bytes_of(storage);
    text[0] = '0';
    text[1] = 'x';
    for (uint32_t i = 0; i < 2 * sizeof(uintptr_t); i++) {
        uint32_t digit = (uint32_t)(address >> (4 * (2 * sizeof(uintptr_t) - 1 - i))) & 15u;
        text[2 + i] = (char)(digit < 10 ? '0' + digit : 'a' + digit - 10);
    }
    return kt_string_of((KRef)storage, text, length);
}

/* `Throwable`'s `getStackTraceStrings(trace)`: an `Array<String>` of the frames, one per address. */
KRef Kotlin_getStackTraceStrings(KRef trace) {
    kt_int count = ((KArray *)trace)->length;
    KRef frames = kt_array_new(&kt_type_array, count);
    KRef *slots = (KRef *)((uint8_t *)frames + sizeof(KArray));
    for (kt_int i = 0; i < count; i++) {
        uintptr_t address = *((uintptr_t *)((uint8_t *)trace + sizeof(KArray)) + i);
        slots[i] = kt_frame_text(address);
    }
    return frames;
}
