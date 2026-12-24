//! Persistent threads for the suite's in-process krusty compiles, and the classpath each compile
//! reads.
//!
//! A compile builds a `Classpath` of its own over the jars it names. The decoded libraries are
//! shared by every classpath of the process, so a fresh one costs a few milliseconds and keeps
//! nothing a test could leak into another. The compiles run on threads that outlive the tests, one
//! per concurrent test, with the stack depth a compile needs.

use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use krusty::jvm::classpath::Classpath;

/// The classpath of `cp_jars` and `jdk_modules` for one compile.
pub(crate) fn fresh_classpath(cp_jars: &[PathBuf], jdk_modules: Option<&Path>) -> Arc<Classpath> {
    let mut paths = cp_jars.to_vec();
    if let Some(path) = jdk_modules {
        paths.push(path.to_path_buf());
    }
    Arc::new(Classpath::new(paths))
}

/// How many tests libtest runs at once: `--test-threads`, then `RUST_TEST_THREADS`, then the
/// host's parallelism, in libtest's own order.
fn concurrent_tests() -> usize {
    let mut arguments = std::env::args();
    let mut requested = None;
    while let Some(argument) = arguments.next() {
        if let Some(value) = argument.strip_prefix("--test-threads=") {
            requested = value.parse().ok();
        } else if argument == "--test-threads" {
            requested = arguments.next().and_then(|value| value.parse().ok());
        }
    }
    requested
        .or_else(|| std::env::var("RUST_TEST_THREADS").ok()?.parse().ok())
        .filter(|threads| *threads > 0)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from))
}

/// Start `count` threads that live until the pool is dropped.
fn start_compiler_threads(count: usize) -> rayon::ThreadPool {
    // A test thread's stack is `RUST_MIN_STACK`; a compile needs the same depth here.
    let stack = std::env::var("RUST_MIN_STACK")
        .ok()
        .and_then(|bytes| bytes.parse().ok())
        .unwrap_or(128 << 20);
    rayon::ThreadPoolBuilder::new()
        .num_threads(count)
        .stack_size(stack)
        .thread_name(|index| format!("krusty-compiler-{index}"))
        .build()
        .expect("compiler threads start")
}

/// Run `compile` on one of the suite's persistent compiler threads and wait for its result. A
/// call from a compiler thread runs in place.
///
/// A panic in `compile` is raised again on the calling thread with its message, so libtest
/// records it in the calling test's output.
#[track_caller]
pub(crate) fn on_compiler_thread<R: Send>(compile: impl FnOnce() -> R + Send) -> R {
    static THREADS: OnceLock<rayon::ThreadPool> = OnceLock::new();
    run_on(
        THREADS.get_or_init(|| start_compiler_threads(concurrent_tests())),
        compile,
    )
}

#[track_caller]
fn run_on<R: Send>(threads: &rayon::ThreadPool, compile: impl FnOnce() -> R + Send) -> R {
    let outcome = threads.install(|| catch_unwind(AssertUnwindSafe(compile)));
    match outcome {
        Ok(result) => result,
        Err(payload) => raise_again(payload),
    }
}

#[track_caller]
fn raise_again(payload: Box<dyn Any + Send>) -> ! {
    if let Some(message) = payload.downcast_ref::<String>() {
        panic!("{message}");
    }
    if let Some(message) = payload.downcast_ref::<&str>() {
        panic!("{message}");
    }
    std::panic::resume_unwind(payload)
}

#[cfg(test)]
mod tests {
    use super::{fresh_classpath, run_on, start_compiler_threads};

    #[test]
    fn a_panicking_compile_fails_the_calling_test_with_its_message() {
        let threads = start_compiler_threads(1);
        let failure = std::thread::scope(|scope| {
            scope
                .spawn(|| run_on(&threads, || panic!("the compile failed")))
                .join()
                .expect_err("the panic reaches the caller")
        });
        assert_eq!(
            failure.downcast_ref::<String>().map(String::as_str),
            Some("the compile failed")
        );
    }

    #[test]
    fn every_compile_reads_a_classpath_of_its_own() {
        let jars = [super::super::stdlib_jar()];
        let first = fresh_classpath(&jars, None);
        let second = fresh_classpath(&jars, None);
        assert_ne!(first.id(), second.id());
    }
}
