/* PLATFORM-SPECIFIC: the Native runtime's stop-the-world contract for threads that run without the
   mutator lock; Kotlin code cannot run unlocked yet, so only C threads exercise it.

   Several threads open a window (`kt_window_open`) and allocate from their own leases with
   `kt_gc_allocate_in_window`, polling as they go, so they really run at the same time. Each builds a
   list it holds only in its own frame, then checks it. While they run, a collector thread keeps asking
   for collections the way an allocation that finds the heap full does, and the workers' own slow
   allocations (a lease with no room) collect too: so a collection starts while others are inside
   windows, two threads ask at once, and the world is stopped and resumed thousands of times.

   What a stop must keep true, each checked here or by the runtime's own assertions:
   - a list a thread holds only through its window's stack and registers survives every collection;
   - no thread allocates in a window while a collection runs (the runtime fails if one does);
   - a thread that leaves its window while the world is stopped waits for the collection;
   - threads start and end between stops, and a thread blocked in foreign code is not waited for. */
#include "driver_threads.h"

typedef struct Node {
    KObjectHeader header;
    struct Node *next;
    kt_long value;
} Node;

static const uint32_t node_references[] = {offsetof(Node, next)};
static const KType node_type = {
    .name = "Node",
    .name_length = 4,
    .instance_size = sizeof(Node),
    .reference_count = 1,
    .reference_offsets = node_references,
};

#define WORKERS 4
#define ROUNDS 60
#define KEPT 400
#define COLLECTIONS 200

static uint32_t finished_workers;
static uint32_t blocked_in_foreign_code;

static Node *make(KThread *self, Node *next, kt_long value) {
    Node *made = (Node *)kt_gc_allocate_in_window(self, &node_type, sizeof(Node));
    if (made == NULL) {
        /* The lease has no room: leave the window, allocate with the lock (which may collect), and
           come back. `next` is a local of this frame, so it is a root while the window is shut. */
        kt_window_close(self);
        made = (Node *)kt_gc_allocate(&node_type, sizeof(Node));
        self = kt_window_open();
        (void)self;
    }
    made->next = next;
    made->value = value;
    return made;
}

__attribute__((noinline)) static void work(long worker) {
    /* Take a lease with the lock held: the first allocation of a thread on a second thread's heap. */
    Node *warm = (Node *)kt_gc_allocate(&node_type, sizeof(Node));
    (void)warm;
    KThread *self = kt_window_open();
    for (int round = 0; round < ROUNDS; round++) {
        Node *list = NULL;
        for (int index = 0; index < KEPT; index++) {
            list = make(self, list, (kt_long)worker * 1000000 + round * 1000 + index);
            /* Garbage beside the list, so a collection has something to free. */
            (void)make(self, NULL, -1);
            kt_window_poll(self);
        }
        int expected = KEPT;
        for (Node *at = list; at != NULL; at = at->next) {
            expected--;
            if (at->header.type != &node_type ||
                at->value != (kt_long)worker * 1000000 + round * 1000 + expected) {
                KT_SYS_FAIL("a list a window thread held was collected or overwritten\n");
            }
            if (expected % 50 == 0) {
                kt_window_poll(self);
            }
        }
        if (expected != 0) {
            KT_SYS_FAIL("a list a window thread held lost nodes\n");
        }
    }
    kt_window_close(self);
}

static void worker_routine(void *argument) {
    uintptr_t bottom = 0;
    KThreadEntry entry;
    kt_callback_enter(&entry, &bottom);
    work((long)argument);
    kt_callback_leave(&entry);
    __atomic_add_fetch(&finished_workers, 1, __ATOMIC_SEQ_CST);
}

/* Blocks in "foreign code" for the whole test: a stop must not wait for it. */
static void sleeper_routine(void *argument) {
    (void)argument;
    uintptr_t bottom = 0;
    KThreadEntry entry;
    kt_callback_enter(&entry, &bottom);
    KThread *self = kt_native_enter();
    __atomic_store_n(&blocked_in_foreign_code, 1, __ATOMIC_SEQ_CST);
    while (__atomic_load_n(&finished_workers, __ATOMIC_SEQ_CST) < WORKERS) {
        kt_syscall(KT_SYS_SCHED_YIELD, 0, 0, 0, 0, 0, 0);
    }
    kt_native_leave(self);
    kt_callback_leave(&entry);
}

/* Asks for collections for as long as the workers run, from a thread of its own. */
static void collector_routine(void *argument) {
    (void)argument;
    uintptr_t bottom = 0;
    KThreadEntry entry;
    kt_callback_enter(&entry, &bottom);
    for (int count = 0; count < COLLECTIONS &&
                        __atomic_load_n(&finished_workers, __ATOMIC_SEQ_CST) < WORKERS;
         count++) {
        kt_gc_collect();
        KThread *self = kt_native_enter();
        kt_syscall(KT_SYS_SCHED_YIELD, 0, 0, 0, 0, 0, 0);
        kt_native_leave(self);
    }
    kt_callback_leave(&entry);
}

/* A thread that opens a window inside an initializer is away from it like one in a foreign call:
   compiled reads of initializer state must wait, which `kt_blocked_inits` tells them. */
extern uint32_t kt_blocked_inits;
typedef struct {
    uintptr_t key;
    void *outer;
} InitializerRecord;
void kt_initializer_enter(uintptr_t key, InitializerRecord *record);
void kt_initializer_leave(void);

static void check_a_window_inside_an_initializer_blocks_readers(void) {
    if (!(kt_blocked_inits == 0)) {
        KT_SYS_FAIL("an initializer is blocked before any window\n");
    }
    InitializerRecord record;
    kt_initializer_enter(1, &record);
    KThread *self = kt_window_open();
    if (!(kt_blocked_inits == 1)) {
        KT_SYS_FAIL("a window inside an initializer did not block readers\n");
    }
    kt_window_close(self);
    kt_initializer_leave();
    if (!(kt_blocked_inits == 0)) {
        KT_SYS_FAIL("closing the window did not unblock readers\n");
    }
    self = kt_window_open();
    if (!(kt_blocked_inits == 0)) {
        KT_SYS_FAIL("a window outside an initializer blocked readers\n");
    }
    kt_window_close(self);
}

void kt_program_entry(void) {
    uintptr_t bottom = 0;
    kt_runtime_init(&bottom);
    check_a_window_inside_an_initializer_blocks_readers();

    DriverThread sleeper;
    driver_thread_start(&sleeper, sleeper_routine, NULL);
    DriverThread workers[WORKERS];
    DriverThread collectors[2];
    for (long worker = 0; worker < WORKERS; worker++) {
        driver_thread_start(&workers[worker], worker_routine, (void *)worker);
    }
    /* Two threads ask for collections at the same time. */
    driver_thread_start(&collectors[0], collector_routine, NULL);
    driver_thread_start(&collectors[1], collector_routine, NULL);
    for (int worker = 0; worker < WORKERS; worker++) {
        driver_thread_join(&workers[worker]);
    }
    driver_thread_join(&collectors[0]);
    driver_thread_join(&collectors[1]);
    driver_thread_join(&sleeper);
    kt_gc_collect();
    kt_sys_write(1, "OK\n", 3);
}
