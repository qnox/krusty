/* A runtime-created worker retains its private list across a native callback and a collection
   on another thread while parked. No argument or global points at the list. */
#include "transcript.h"

typedef struct Node {
    KObjectHeader header;
    struct Node *next;
    kt_int value;
} Node;

static const uint32_t node_references[] = {offsetof(Node, next)};
static const KType node_type = {
    .name = "Node",
    .name_length = 4,
    .instance_size = sizeof(Node),
    .reference_count = 1,
    .reference_offsets = node_references,
};

static uint32_t ready;
static uint32_t resume_worker;
static kt_int result_count;
static kt_long result_sum;

static Node *new_node(Node *next, kt_int value) {
    Node *node = (Node *)kt_gc_allocate(&node_type, sizeof(Node));
    node->next = next;
    node->value = value;
    return node;
}

__attribute__((noinline)) static void worker(KRef argument) {
    kt_int count = kt_unbox_int(argument);
    Node *list = NULL;
    for (kt_int value = 1; value <= count; value++)
        list = new_node(list, value);

    KThread *released = kt_native_enter();
    KThreadEntry callback;
    kt_callback_enter(&callback, __builtin_frame_address(0));
    kt_gc_collect();
    kt_callback_leave(&callback);
    __atomic_store_n(&ready, 1, __ATOMIC_RELEASE);
    while (!__atomic_load_n(&resume_worker, __ATOMIC_ACQUIRE)) {}
    kt_native_leave(released);

    for (Node *node = list; node; node = node->next) {
        CHECK(node->header.type == &node_type, "collector lost the parked thread's object\n");
        CHECK(node->value == count - result_count, "collector changed a parked thread's value\n");
        result_sum += node->value;
        result_count++;
    }
}

__attribute__((noinline)) static void collect_other_thread(void) {
    kt_gc_collect();
    for (int i = 0; i < 8192; ++i)
        (void)new_node(NULL, -1);
    kt_gc_collect();
}

void kt_program_entry(void) {
    kt_runtime_init(__builtin_frame_address(0));
    KThreadHandle *started = kt_thread_start(worker, kt_box_int(64));
    KThread *released = kt_native_enter();
    while (!__atomic_load_n(&ready, __ATOMIC_ACQUIRE)) {}
    kt_native_leave(released);

    collect_other_thread();
    __atomic_store_n(&resume_worker, 1, __ATOMIC_RELEASE);
    kt_thread_join(started);
    kt_gc_collect();

    say("count=");
    say_long(result_count);
    say(" sum=");
    say_long(result_sum);
    say("\nOK\n");
}
