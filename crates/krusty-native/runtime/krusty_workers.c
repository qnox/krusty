/* krusty native runtime: `kotlin.native.concurrent.Worker`, the part the standard library's
   `@GCUnsafeCall("Kotlin_Worker_*")` entries need to park a thread and wake it again, and the
   `ExternalRCRef` handles those entries pass jobs through.

   kotlinx.coroutines' `runBlocking` on Native parks its thread with `Worker.park(…, process = true)`
   and wakes it with `Worker.current.executeAfter(0) {}`; its event loop schedules delayed
   resumptions the same way. That is the contract implemented here, with Kotlin/Native's semantics
   (`Worker.cpp`):

   * Every thread that runs Kotlin has one worker, created the first time it asks for it, with the
     next id from 1. `Worker.start` makes a worker of its own, whose thread runs its queue.
   * `executeAfter(0)` appends to the worker's queue; a positive delay waits in a list ordered by
     its due time, and moves to the queue once due. Only `park` moves due jobs; `processQueue`
     runs one job already in the queue.
   * `park(timeout, process)` waits until the queue is not empty, the timeout (microseconds, -1 for
     none) elapsed, or a delayed job came due. With `process` it then runs one queued job and answers
     whether it did; without it it answers whether a job arrived.
   * Parking and processing are for the current worker only.
   * A job's exception ends the process as an exception nothing caught does.

   Everything here runs while holding the mutator lock, so the registry and queues need no lock of
   their own. Only the wait itself releases it, and a job added meanwhile bumps `wake` before it wakes
   the futex, so a job added between the check and the sleep is never missed. */
#include "krusty_internal.h"

/* ---- ExternalRCRef -----------------------------------------------------------------------------

   A handle the runtime keeps a Kotlin reference in, so foreign code can hold a Kotlin object: here a
   node in raw mapped memory. While a node is allocated its value is a GC root. The count is
   Kotlin/Native's: `create…` retains once, `retain`/`release` adjust it and `dispose` frees the
   node. Kotlin/Native's object is only weakly held when the count is zero; this one stays rooted
   until disposed, which keeps it alive for at least as long. The unretained form, which needs a
   weak reference, is not supported. */
typedef struct KExternalRef {
    KRef value;
    int64_t count;
    struct KExternalRef *next_free;
} KExternalRef;

#define KT_SLAB_BYTES 4096
static KExternalRef *kt_external_free;

static KExternalRef *kt_external_allocate(void) {
    if (kt_external_free == NULL) {
        KExternalRef *slab = (KExternalRef *)kt_map(KT_SLAB_BYTES);
        size_t nodes = KT_SLAB_BYTES / sizeof(KExternalRef);
        for (size_t i = 0; i < nodes; i++) {
            /* The slot is registered once; a freed node's value is NULL, so it roots nothing. */
            kt_gc_add_global_root((void **)&slab[i].value);
            slab[i].next_free = kt_external_free;
            kt_external_free = &slab[i];
        }
    }
    KExternalRef *node = kt_external_free;
    kt_external_free = node->next_free;
    node->next_free = NULL;
    return node;
}

void *Kotlin_native_internal_ref_createRetainedExternalRCRef(KRef value) {
    KExternalRef *node = kt_external_allocate();
    node->value = value;
    node->count = 1;
    return node;
}

KRef Kotlin_native_internal_ref_dereferenceExternalRCRef(void *reference) {
    return ((KExternalRef *)reference)->value;
}

KRef Kotlin_native_internal_ref_dereferenceExternalRCRefOrNull(void *reference) {
    return ((KExternalRef *)reference)->value;
}

void Kotlin_native_internal_ref_retainExternalRCRef(void *reference) {
    ((KExternalRef *)reference)->count++;
}

void Kotlin_native_internal_ref_releaseExternalRCRef(void *reference) {
    ((KExternalRef *)reference)->count--;
}

void Kotlin_native_internal_ref_disposeExternalRCRef(void *reference) {
    KExternalRef *node = (KExternalRef *)reference;
    node->value = NULL;
    node->count = 0;
    node->next_free = kt_external_free;
    kt_external_free = node;
}

/* ---- raising -----------------------------------------------------------------------------------

   The exceptions the standard library's `ThrowWorker…` exports raise for the runtime, with the same
   messages. They are `IllegalStateException`s, which the runtime can make itself. */
static void kt_worker_fail(const char *message, size_t length) {
    kt_illegal_state(kt_string_utf8(message, (kt_int)length));
}

#define KT_WORKER_FAIL(literal) kt_worker_fail(literal, sizeof(literal) - 1)

/* ---- workers ----------------------------------------------------------------------------------- */

typedef struct KWorkerJob {
    struct KWorkerJob *next;
    void *operation;
    int64_t due_us;
    /* A `Worker.execute` job: the handle of the producer's result, which `operation`, the job
       function, takes; and the id of the future that receives its result. Zero for other jobs. */
    void *argument;
    int32_t future;
} KWorkerJob;

typedef struct KWorker {
    struct KWorker *next;
    int32_t id;
    bool terminated;
    /* A worker `Worker.start` made, whose thread runs `kt_worker_thread` until it is asked to stop. */
    bool started;
    KThread *thread;
    /* The thread of a started worker, joined once after the worker has ended. */
    KThreadHandle *handle;
    /* The handle of the name `Worker.start` was given (null for an unnamed worker), which this
       worker keeps until it ends. */
    void *name;
    /* Whether a job's exception is reported and ends the process; `Worker.start`'s
       `errorReporting`. A worker the thread made for itself reports. */
    bool error_reporting;
    KWorkerJob *queue_head;
    KWorkerJob *queue_tail;
    /* Delayed jobs by due time, earliest first. */
    KWorkerJob *delayed;
    /* Advanced by every job added, and what a parked thread sleeps on. */
    uint32_t wake;
} KWorker;

static KWorker *kt_workers;
static int32_t kt_next_worker_id = 1;
static KWorkerJob *kt_job_free;

static KWorkerJob *kt_job_allocate(void) {
    if (kt_job_free == NULL) {
        KWorkerJob *slab = (KWorkerJob *)kt_map(KT_SLAB_BYTES);
        for (size_t i = 0; i < KT_SLAB_BYTES / sizeof(KWorkerJob); i++) {
            slab[i].next = kt_job_free;
            kt_job_free = &slab[i];
        }
    }
    KWorkerJob *job = kt_job_free;
    kt_job_free = job->next;
    job->next = NULL;
    job->argument = NULL;
    job->future = 0;
    return job;
}

static void kt_job_release(KWorkerJob *job) {
    job->next = kt_job_free;
    kt_job_free = job;
}

static int64_t kt_now_micros(void) { return kt_os_monotonic_ns() / 1000; }

/* The worker of the calling thread, made on first use. */
static KWorker *kt_current_worker(void) {
    KThread *thread = kt_running;
    for (KWorker *worker = kt_workers; worker != NULL; worker = worker->next) {
        if (worker->thread == thread && !worker->terminated) {
            return worker;
        }
    }
    KWorker *worker = (KWorker *)kt_map(sizeof(KWorker));
    worker->id = kt_next_worker_id++;
    worker->thread = thread;
    worker->error_reporting = true;
    worker->next = kt_workers;
    kt_workers = worker;
    return worker;
}

static KWorker *kt_worker_by_id(int32_t id) {
    for (KWorker *worker = kt_workers; worker != NULL; worker = worker->next) {
        if (worker->id == id && !worker->terminated) {
            return worker;
        }
    }
    return NULL;
}

/* The worker `id` named, whether or not it has ended. */
static KWorker *kt_worker_ever_by_id(int32_t id) {
    for (KWorker *candidate = kt_workers; candidate != NULL; candidate = candidate->next) {
        if (candidate->id == id) {
            return candidate;
        }
    }
    return NULL;
}

static void kt_future_dropped(int32_t id);

/* Free a job list and the handle of every job on it: the worker will never run them. */
static void kt_worker_drop_jobs(KWorkerJob *job) {
    while (job != NULL) {
        KWorkerJob *next = job->next;
        /* The termination job has no function, so no handle. */
        if (job->operation != NULL) {
            Kotlin_native_internal_ref_disposeExternalRCRef(job->operation);
        }
        if (job->argument != NULL) {
            Kotlin_native_internal_ref_disposeExternalRCRef(job->argument);
        }
        if (job->future != 0) {
            kt_future_dropped(job->future);
        }
        kt_job_release(job);
        job = next;
    }
}

static void kt_worker_terminate(KWorker *worker);

void kt_workers_thread_ended(KThread *thread) {
    for (KWorker *worker = kt_workers; worker != NULL; worker = worker->next) {
        if (worker->thread == thread) {
            kt_worker_terminate(worker);
        }
    }
}

/* `now + delay`, saturating: a delay too long to represent is one that never comes due. */
static int64_t kt_deadline_after(int64_t now, int64_t delay) {
    return delay > INT64_MAX - now ? INT64_MAX : now + delay;
}

static void kt_worker_wake(KWorker *worker) {
    __atomic_fetch_add(&worker->wake, 1, __ATOMIC_RELEASE);
    kt_sys_futex_wake(&worker->wake, 1);
}

/* Move every delayed job that is due to the end of the queue. */
static void kt_worker_promote_due(KWorker *worker) {
    int64_t now = kt_now_micros();
    while (worker->delayed != NULL && worker->delayed->due_us <= now) {
        KWorkerJob *job = worker->delayed;
        worker->delayed = job->next;
        job->next = NULL;
        if (worker->queue_tail != NULL) {
            worker->queue_tail->next = job;
        } else {
            worker->queue_head = job;
        }
        worker->queue_tail = job;
    }
}

/* Take the current worker's id or raise as Kotlin/Native does when `id` is not the caller's. A
   worker that has ended answers nothing, and parking or processing it does nothing. */
static KWorker *kt_checked_current_worker(int32_t id) {
    KWorker *ended = kt_worker_ever_by_id(id);
    if (ended != NULL && ended->terminated) {
        return NULL;
    }
    KWorker *worker = kt_current_worker();
    if (worker->id != id) {
        KT_WORKER_FAIL("Worker is not current or already terminated");
        return NULL;
    }
    return worker;
}

/* Advanced whenever a started worker ends; `waitTermination` sleeps on it. */
static uint32_t kt_worker_exits;

/* The worker takes no more jobs: those still waiting are dropped. */
static void kt_worker_terminate(KWorker *worker) {
    worker->terminated = true;
    worker->thread = NULL;
    if (worker->name != NULL) {
        Kotlin_native_internal_ref_releaseExternalRCRef(worker->name);
        Kotlin_native_internal_ref_disposeExternalRCRef(worker->name);
        worker->name = NULL;
    }
    kt_worker_drop_jobs(worker->queue_head);
    kt_worker_drop_jobs(worker->delayed);
    worker->queue_head = worker->queue_tail = worker->delayed = NULL;
    if (worker->started) {
        __atomic_fetch_add(&kt_worker_exits, 1, __ATOMIC_RELEASE);
        kt_sys_futex_wake(&kt_worker_exits, 1 << 30);
    }
}

static void kt_worker_run_execute_job(KWorker *worker, void *operation, void *argument, int32_t future);

/* Run the first queued job. Answers whether a job ran: the termination job does not count. */
static bool kt_worker_process_one(KWorker *worker) {
    KWorkerJob *job = worker->queue_head;
    if (job == NULL) {
        return false;
    }
    worker->queue_head = job->next;
    if (worker->queue_head == NULL) {
        worker->queue_tail = NULL;
    }
    void *operation = job->operation;
    void *argument = job->argument;
    int32_t future = job->future;
    kt_job_release(job);
    if (future != 0) {
        kt_worker_run_execute_job(worker, operation, argument, future);
        return true;
    }
    if (operation == NULL) {
        /* The termination job has no function to run, and Kotlin/Native answers that no job ran. */
        kt_worker_terminate(worker);
        return false;
    }
    /* The library's `WorkerExecuteAfterLaunchpad`: take the function out of its handle, free the
       handle, and run the function, a `() -> Unit`. */
    KRef function = Kotlin_native_internal_ref_dereferenceExternalRCRef(operation);
    Kotlin_native_internal_ref_releaseExternalRCRef(operation);
    Kotlin_native_internal_ref_disposeExternalRCRef(operation);
    KThread *window = kt_job_window_open();
    kt_itf__1_function_0(function);
    kt_job_window_close(window);
    if (KT_PENDING != NULL) {
        KRef thrown = KT_PENDING;
        kt_clear_pending();
        if (worker->error_reporting) {
            /* `Worker.start`'s default: an exception nothing caught goes through the program's
               unhandled exception hook, and ends the process when no hook handles it. */
            Kotlin_processUnhandledException(thrown);
        }
    }
    return true;
}

int32_t Kotlin_Worker_currentInternal(void) { return kt_current_worker()->id; }

void Kotlin_Worker_executeAfterInternal(int32_t id, void *operation, int64_t after_us) {
    KWorker *worker = kt_worker_by_id(id);
    if (worker == NULL) {
        KT_WORKER_FAIL("Worker is already terminated");
        return;
    }
    KWorkerJob *job = kt_job_allocate();
    job->operation = operation;
    if (after_us == 0) {
        if (worker->queue_tail != NULL) {
            worker->queue_tail->next = job;
        } else {
            worker->queue_head = job;
        }
        worker->queue_tail = job;
    } else {
        job->due_us = kt_deadline_after(kt_now_micros(), after_us);
        KWorkerJob **link = &worker->delayed;
        /* After every job with the same time, as a multiset keeps its insertion order. */
        while (*link != NULL && (*link)->due_us <= job->due_us) {
            link = &(*link)->next;
        }
        job->next = *link;
        *link = job;
    }
    kt_worker_wake(worker);
}

bool Kotlin_Worker_processQueueInternal(int32_t id) {
    KWorker *worker = kt_checked_current_worker(id);
    return worker != NULL && kt_worker_process_one(worker);
}

bool Kotlin_Worker_parkInternal(int32_t id, int64_t timeout_us, bool process) {
    KWorker *worker = kt_checked_current_worker(id);
    if (worker == NULL) {
        return false;
    }
    int64_t deadline = timeout_us >= 0 ? kt_deadline_after(kt_now_micros(), timeout_us) : 0;
    bool arrived;
    for (;;) {
        kt_worker_promote_due(worker);
        arrived = worker->queue_head != NULL;
        if (arrived) {
            break;
        }
        /* How long to sleep: until the timeout or the earliest delayed job, whichever is first. */
        int64_t now = kt_now_micros();
        int64_t wait = -1;
        if (timeout_us >= 0) {
            wait = deadline - now;
            if (wait <= 0) {
                break;
            }
        }
        if (worker->delayed != NULL) {
            int64_t until = worker->delayed->due_us - now;
            if (until < 0) {
                until = 0;
            }
            if (wait < 0 || until < wait) {
                wait = until;
            }
        }
        /* Kotlin/Native cuts one wait at 10^13 microseconds; so does this one. */
        if (wait > 10000000000000LL) {
            wait = 10000000000000LL;
        }
        uint32_t seen = __atomic_load_n(&worker->wake, __ATOMIC_ACQUIRE);
        KThread *released = kt_native_enter();
        kt_sys_futex_wait_micros(&worker->wake, seen, wait);
        kt_native_leave(released);
    }
    if (!process) {
        return arrived;
    }
    return arrived && kt_worker_process_one(worker);
}

/* The worker's name: the one `Worker.start` was given, and null for a worker without one, which
   Kotlin/Native reports as a null name. */
void *Kotlin_Worker_getNameInternal(int32_t id) {
    KWorker *worker = kt_worker_by_id(id);
    if (worker == NULL) {
        KT_WORKER_FAIL("Worker is already terminated");
        return NULL;
    }
    KRef name = worker->name != NULL ? Kotlin_native_internal_ref_dereferenceExternalRCRef(worker->name) : NULL;
    return Kotlin_native_internal_ref_createRetainedExternalRCRef(name);
}

/* ---- starting and ending workers ---------------------------------------------------------------

   `Worker.start` makes a thread that runs the worker's queue until its termination job runs: the thread
   parks for jobs the way `Worker.park` does and runs each as it arrives, so a job added from any
   thread wakes it. A job's exception ends the process (`Worker.start`'s default error reporting).
   The worker keeps the name it was started with; with `errorReporting` off a job's exception is
   discarded. */
/* The worker a started thread runs is the one that started it: `Kotlin_Worker_startInternal` passes
   the worker's id as the thread's argument. Two workers started one after the other each get a
   thread, and which thread the scheduler runs first says nothing about which worker it serves; a
   thread that took "the oldest worker nobody serves yet" could serve the other worker's queue, and
   the join of a worker that ended would wait for a thread still parked on a different one. The id
   is a small integer, not a reference, which the collector reads as a word and finds no object at. */
static void kt_worker_thread(KRef argument) {
    KWorker *worker = kt_worker_ever_by_id((int32_t)(uintptr_t)argument);
    if (worker == NULL || worker->terminated) {
        return;
    }
    worker->thread = kt_running;
    /* The termination job ends the worker from here, once the jobs before it have run. */
    while (!worker->terminated) {
        Kotlin_Worker_parkInternal(worker->id, -1, true);
    }
}

/* Join the thread of a started worker that has ended, exactly once, whoever gets here first. */
static void kt_worker_reap(KWorker *worker) {
    if (!worker->terminated || worker->handle == NULL) {
        return;
    }
    KThreadHandle *handle = __atomic_exchange_n(&worker->handle, NULL, __ATOMIC_ACQ_REL);
    if (handle != NULL) {
        kt_thread_join(handle);
    }
}

int32_t Kotlin_Worker_startInternal(bool error_reporting, void *name) {
    KWorker *worker = (KWorker *)kt_map(sizeof(KWorker));
    worker->id = kt_next_worker_id++;
    worker->name = name;
    worker->error_reporting = error_reporting;
    worker->started = true;
    worker->next = kt_workers;
    kt_workers = worker;
    /* Workers that ended earlier have only their thread left to reclaim. */
    for (KWorker *ended = kt_workers; ended != NULL; ended = ended->next) {
        kt_worker_reap(ended);
    }
    worker->handle = kt_thread_start(kt_worker_thread, (KRef)(uintptr_t)worker->id);
    return worker->id;
}

/* A termination future: `Worker.requestTermination` answers its id, and it is computed once the
   termination job has run, which ends the worker it names. */
typedef struct KTerminationFuture {
    struct KTerminationFuture *next;
    int32_t id;
    int32_t worker;
} KTerminationFuture;

static KTerminationFuture *kt_termination_futures;
static int32_t kt_next_termination_future = 1;

/* ---- Worker.execute ---------------------------------------------------------------------------

   `execute(mode, producer, job)` runs `producer` on the calling thread and queues `job`, a function
   value, with the producer's result for the worker. Its future records how the job ended: with a
   result, held as a retained handle; with an exception; or dropped with its worker before it ran. */
/* The library's `FutureState` values. */
#define KT_FUTURE_INVALID 0
#define KT_FUTURE_SCHEDULED 1
#define KT_FUTURE_COMPUTED 2
#define KT_FUTURE_CANCELLED 3
#define KT_FUTURE_THROWN 4

typedef struct KExecuteFuture {
    struct KExecuteFuture *next;
    int32_t id;
    int32_t worker;
    /* A `FutureState` value: `SCHEDULED` until the job has ended. */
    int32_t state;
    /* The result's handle, of a `COMPUTED` future. */
    void *result;
} KExecuteFuture;

static KExecuteFuture *kt_execute_futures;
/* Consumed futures, reused so the records do not grow with the number of jobs run. */
static KExecuteFuture *kt_execute_futures_free;

/* Advanced whenever an execute future is computed or dropped; `consume` sleeps on it. */
static uint32_t kt_future_changes;

static KExecuteFuture *kt_execute_future_by_id(int32_t id) {
    for (KExecuteFuture *future = kt_execute_futures; future != NULL; future = future->next) {
        if (future->id == id) {
            return future;
        }
    }
    return NULL;
}

static void kt_future_changed(void) {
    __atomic_fetch_add(&kt_future_changes, 1, __ATOMIC_RELEASE);
    kt_sys_futex_wake(&kt_future_changes, 1 << 30);
}

static void kt_future_dropped(int32_t id) {
    KExecuteFuture *future = kt_execute_future_by_id(id);
    if (future != NULL) {
        future->state = KT_FUTURE_CANCELLED;
        kt_future_changed();
    }
}

static void kt_worker_run_execute_job(KWorker *worker, void *operation, void *argument,
                                      int32_t future_id) {
    KRef function = Kotlin_native_internal_ref_dereferenceExternalRCRef(operation);
    KRef input = Kotlin_native_internal_ref_dereferenceExternalRCRef(argument);
    Kotlin_native_internal_ref_disposeExternalRCRef(operation);
    Kotlin_native_internal_ref_disposeExternalRCRef(argument);
    KThread *window = kt_job_window_open();
    KRef output = kt_itf__1_function_1(function, input);
    kt_job_window_close(window);
    KRef thrown = KT_PENDING;
    if (thrown != NULL) {
        kt_clear_pending();
        /* Kotlin/Native writes the report of an `execute` job's exception and carries on: the
           unhandled exception hook is not run, and the future records the failure. */
        if (worker->error_reporting) {
            kt_report_unhandled(thrown);
        }
    }
    KExecuteFuture *future = kt_execute_future_by_id(future_id);
    if (future != NULL) {
        if (thrown != NULL) {
            future->state = KT_FUTURE_THROWN;
        } else {
            future->result = Kotlin_native_internal_ref_createRetainedExternalRCRef(output);
            future->state = KT_FUTURE_COMPUTED;
        }
        kt_future_changed();
    }
}

/* `Worker.execute`: the future's id, or zero with an exception pending. */
int32_t kt_worker_execute(int32_t id, KRef producer, KRef job) {
    KWorker *worker = kt_worker_by_id(id);
    if (worker == NULL) {
        KT_WORKER_FAIL("Worker is already terminated");
        return 0;
    }
    KRef input = kt_itf__1_function_0(producer);
    if (KT_PENDING != NULL) {
        return 0;
    }
    /* The producer may have ended the worker. */
    worker = kt_worker_by_id(id);
    if (worker == NULL) {
        KT_WORKER_FAIL("Worker is already terminated");
        return 0;
    }
    KWorkerJob *queued = kt_job_allocate();
    queued->argument = Kotlin_native_internal_ref_createRetainedExternalRCRef(input);
    queued->operation = Kotlin_native_internal_ref_createRetainedExternalRCRef(job);
    KExecuteFuture *future = kt_execute_futures_free;
    if (future != NULL) {
        kt_execute_futures_free = future->next;
    } else {
        future = (KExecuteFuture *)kt_map(KT_SLAB_BYTES);
        for (size_t i = 1; i < KT_SLAB_BYTES / sizeof(KExecuteFuture); i++) {
            future[i].next = kt_execute_futures_free;
            kt_execute_futures_free = &future[i];
        }
    }
    future->state = KT_FUTURE_SCHEDULED;
    future->result = NULL;
    future->id = kt_next_termination_future++;
    future->worker = id;
    future->next = kt_execute_futures;
    kt_execute_futures = future;
    queued->future = future->id;
    if (worker->queue_tail != NULL) {
        worker->queue_tail->next = queued;
    } else {
        worker->queue_head = queued;
    }
    worker->queue_tail = queued;
    kt_worker_wake(worker);
    return future->id;
}

/* `Future.consume` of the execute future `id`: wait until its job has ended, then forget the future
   and answer the retained handle of the result, which holds null for a cancelled job. A job that
   threw has no result: reading it raises an `IllegalStateException` without a message, and the
   future stays. The record is looked up again after each wait, since another thread may have
   consumed the future meanwhile and a later `execute` reused its record. */
static void *kt_consume_execute_future(int32_t id) {
    for (;;) {
        KExecuteFuture **link = &kt_execute_futures;
        while (*link != NULL && (*link)->id != id) {
            link = &(*link)->next;
        }
        KExecuteFuture *future = *link;
        if (future == NULL) {
            KT_WORKER_FAIL("Future is invalid");
            return NULL;
        }
        if (future->state == KT_FUTURE_THROWN) {
            kt_throw(kt_throwable_new(&kt_type_illegal_state_exception, NULL));
            return NULL;
        }
        if (future->state != KT_FUTURE_SCHEDULED) {
            void *result = future->state == KT_FUTURE_COMPUTED
                               ? future->result
                               : Kotlin_native_internal_ref_createRetainedExternalRCRef(NULL);
            *link = future->next;
            future->next = kt_execute_futures_free;
            kt_execute_futures_free = future;
            return result;
        }
        KWorker *worker = kt_worker_ever_by_id(future->worker);
        if (worker == NULL || !worker->started) {
            /* Nothing will compute it: the worker is this thread's own, and so cannot run while
               this call waits. */
            KT_WORKER_FAIL("Future is not computed");
            return NULL;
        }
        uint32_t seen = __atomic_load_n(&kt_future_changes, __ATOMIC_ACQUIRE);
        KThread *released = kt_native_enter();
        kt_sys_futex_wait(&kt_future_changes, seen);
        kt_native_leave(released);
    }
}

/* `Worker.requestTermination(processScheduledJobs)`: queue the termination job, which ends the
   worker when it runs, as Kotlin/Native's `putJob(job, !processScheduledJobs)` does. With
   `process_scheduled` it queues behind the jobs already queued, and behind the delayed ones; without
   it it goes in front, so that the jobs already queued are dropped. The worker keeps taking jobs
   until the job runs, and those arriving later queue behind it. */
int32_t Kotlin_Worker_requestTerminationWorkerInternal(int32_t id, bool process_scheduled) {
    KWorker *worker = kt_worker_by_id(id);
    if (worker == NULL) {
        KT_WORKER_FAIL("Worker is already terminated");
        return 0;
    }
    KWorkerJob *job = kt_job_allocate();
    job->operation = NULL;
    if (!process_scheduled) {
        job->next = worker->queue_head;
        worker->queue_head = job;
        if (worker->queue_tail == NULL) {
            worker->queue_tail = job;
        }
    } else if (worker->delayed != NULL) {
        KWorkerJob *last = worker->delayed;
        while (last->next != NULL) {
            last = last->next;
        }
        job->due_us = last->due_us;
        last->next = job;
    } else {
        if (worker->queue_tail != NULL) {
            worker->queue_tail->next = job;
        } else {
            worker->queue_head = job;
        }
        worker->queue_tail = job;
    }
    KTerminationFuture *future = (KTerminationFuture *)kt_map(sizeof(KTerminationFuture));
    future->id = kt_next_termination_future++;
    future->worker = id;
    future->next = kt_termination_futures;
    kt_termination_futures = future;
    kt_worker_wake(worker);
    return future->id;
}

/* `Future.state`: an execute future records its own. A termination future is `SCHEDULED` until its
   termination job has run and `COMPUTED` after. An id nothing made, or one already consumed, is
   `INVALID`. */
int32_t Kotlin_Worker_stateOfFuture(int32_t id) {
    KExecuteFuture *executed = kt_execute_future_by_id(id);
    if (executed != NULL) {
        return executed->state;
    }
    for (KTerminationFuture *future = kt_termination_futures; future != NULL; future = future->next) {
        if (future->id == id) {
            KWorker *worker = kt_worker_ever_by_id(future->worker);
            return worker != NULL && worker->terminated ? KT_FUTURE_COMPUTED : KT_FUTURE_SCHEDULED;
        }
    }
    return KT_FUTURE_INVALID;
}

void Kotlin_Worker_waitTermination(int32_t id);

/* `Future.consume` of a termination future: forget the future (its state is
   `INVALID` from then on) and answer the retained reference of its result. A termination computes
   no value, so the reference holds `null`. A started worker's future waits for the worker to end. */
void *Kotlin_Worker_consumeFuture(int32_t id) {
    if (kt_execute_future_by_id(id) != NULL) {
        return kt_consume_execute_future(id);
    }
    KTerminationFuture *future = kt_termination_futures;
    while (future != NULL && future->id != id) {
        future = future->next;
    }
    if (future == NULL) {
        KT_WORKER_FAIL("Future is invalid");
        return NULL;
    }
    KWorker *worker = kt_worker_ever_by_id(future->worker);
    if (worker != NULL && worker->started) {
        /* The wait releases the mutator lock, so other threads may change the registry meanwhile. */
        Kotlin_Worker_waitTermination(future->worker);
    } else if (worker == NULL || !worker->terminated) {
        /* The termination job of a worker the thread made for itself runs on this thread, so
           nothing could compute the future while this call waits. */
        KT_WORKER_FAIL("Future is not computed");
        return NULL;
    }
    /* Find the future's link again: it may have moved while this thread waited. */
    for (KTerminationFuture **link = &kt_termination_futures; *link != NULL; link = &(*link)->next) {
        if (*link == future) {
            *link = future->next;
            return Kotlin_native_internal_ref_createRetainedExternalRCRef(NULL);
        }
    }
    KT_WORKER_FAIL("Future is invalid");
    return NULL;
}

/* `Worker.waitTermination`: block until the worker has ended. A worker that is not there, or is
   already over, has ended. */
void Kotlin_Worker_waitTermination(int32_t id) {
    KWorker *worker = kt_worker_ever_by_id(id);
    if (worker == NULL) {
        return;
    }
    while (!worker->terminated) {
        uint32_t seen = __atomic_load_n(&kt_worker_exits, __ATOMIC_ACQUIRE);
        if (worker->terminated) {
            break;
        }
        KThread *released = kt_native_enter();
        kt_sys_futex_wait(&kt_worker_exits, seen);
        kt_native_leave(released);
    }
    kt_worker_reap(worker);
}
