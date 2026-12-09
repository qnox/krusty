//! Persistent threads for the suite's in-process krusty compiles.
//!
//! A `Classpath` decodes the library declarations a compile asks for and keeps them, so the second
//! compile against the same jars costs a fraction of the first. It is single-threaded state, and
//! libtest starts a new thread for every test: a cache that lives on the test's own thread is
//! empty for every test, and each one decodes the standard library and the JDK again. The compiles
//! therefore run on threads that outlive the tests, one per concurrent test, and the loaded
//! classpaths stay with those threads.

use std::any::Any;
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::SystemTime;

use krusty::jvm::classpath::Classpath;

/// How many classpaths one compiler thread keeps loaded. The toolchain's own combinations (the
/// standard library with or without kotlin-reflect, the coroutines jar, a JDK image) are a
/// handful; the bound keeps jars a test wrote for itself from accumulating over a whole run.
const LOADED_CLASSPATHS: usize = 8;

/// One classpath archive as it was when it was loaded: a rewritten file is a different entry.
#[derive(PartialEq, Eq)]
struct LoadedArchive {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

thread_local! {
    /// This thread's loaded classpaths, most recently used first.
    static LOADED: RefCell<Vec<(Vec<LoadedArchive>, Rc<Classpath>)>> =
        const { RefCell::new(Vec::new()) };
}

/// The archives of `paths`, or `None` when an entry is not a regular file. A directory entry is a
/// scratch output of one test: its content can change between two compiles and its path is never
/// seen again, so a classpath naming one is neither validated nor kept.
fn loaded_archives(paths: &[PathBuf]) -> Option<Vec<LoadedArchive>> {
    paths
        .iter()
        .map(|path| {
            let metadata = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
            Some(LoadedArchive {
                path: path.clone(),
                len: metadata.len(),
                modified: metadata.modified().ok(),
            })
        })
        .collect()
}

/// The classpath of `cp_jars` and `jdk_modules`, loaded once per thread while every entry is an
/// unchanged archive. Call it inside [`on_compiler_thread`] to share it between tests.
pub(crate) fn cached_classpath(cp_jars: &[PathBuf], jdk_modules: Option<&Path>) -> Rc<Classpath> {
    let mut paths = cp_jars.to_vec();
    if let Some(path) = jdk_modules {
        paths.push(path.to_path_buf());
    }
    let Some(archives) = loaded_archives(&paths) else {
        return Rc::new(Classpath::new(paths));
    };
    LOADED.with(|loaded| {
        let mut loaded = loaded.borrow_mut();
        let classpath = match loaded.iter().position(|(key, _)| *key == archives) {
            Some(index) => loaded.remove(index).1,
            None => Rc::new(Classpath::new(paths)),
        };
        loaded.insert(0, (archives, classpath.clone()));
        loaded.truncate(LOADED_CLASSPATHS);
        classpath
    })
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

fn compiler_threads() -> &'static rayon::ThreadPool {
    static THREADS: OnceLock<rayon::ThreadPool> = OnceLock::new();
    THREADS.get_or_init(|| {
        // A test thread's stack is `RUST_MIN_STACK`; a compile needs the same depth here.
        let stack = std::env::var("RUST_MIN_STACK")
            .ok()
            .and_then(|bytes| bytes.parse().ok())
            .unwrap_or(128 << 20);
        rayon::ThreadPoolBuilder::new()
            .num_threads(concurrent_tests())
            .stack_size(stack)
            .thread_name(|index| format!("krusty-compiler-{index}"))
            .build()
            .expect("compiler threads start")
    })
}

/// Run `compile` on one of the suite's persistent compiler threads and wait for its result. A
/// call from a compiler thread runs in place.
///
/// A panic in `compile` is raised again on the calling thread with its message, so libtest
/// records it in the calling test's output; the compiler thread drops what it had loaded, because
/// the unwinding compile may have left it half-updated.
#[track_caller]
pub(crate) fn on_compiler_thread<R: Send>(compile: impl FnOnce() -> R + Send) -> R {
    let outcome = compiler_threads().install(|| {
        catch_unwind(AssertUnwindSafe(compile)).inspect_err(|_| {
            LOADED.with(|loaded| loaded.borrow_mut().clear());
        })
    });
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
    use super::{cached_classpath, on_compiler_thread};
    use std::rc::Rc;

    /// Two tests are two threads; the classpath their compiles load is one.
    #[test]
    fn compiles_from_different_threads_share_one_loaded_classpath() {
        let jars = [super::super::stdlib_jar()];
        let loaded_from = |_: usize| {
            let jars = jars.clone();
            std::thread::spawn(move || {
                on_compiler_thread(|| {
                    let classpath = cached_classpath(&jars, None);
                    (std::thread::current().id(), Rc::as_ptr(&classpath) as usize)
                })
            })
            .join()
            .expect("the compile runs")
        };
        let loads = (0..4 * super::concurrent_tests())
            .map(loaded_from)
            .collect::<Vec<_>>();
        for (thread, classpath) in &loads {
            let first = loads
                .iter()
                .find(|(other, _)| other == thread)
                .expect("the thread is in the list");
            assert_eq!(*classpath, first.1, "one classpath per compiler thread");
        }
    }

    #[test]
    fn a_classpath_with_a_directory_entry_is_loaded_for_each_compile() {
        let directory = super::super::scratch_dir().expect("a scratch directory");
        std::fs::create_dir_all(&directory).expect("the directory is created");
        let first = cached_classpath(std::slice::from_ref(&directory), None);
        let second = cached_classpath(std::slice::from_ref(&directory), None);
        assert!(!Rc::ptr_eq(&first, &second));
    }

    #[test]
    fn a_rewritten_archive_is_loaded_again() {
        let directory = super::super::scratch_dir().expect("a scratch directory");
        std::fs::create_dir_all(&directory).expect("the directory is created");
        let jar = directory.join("library.jar");
        std::fs::copy(super::super::stdlib_jar(), &jar).expect("the archive is written");
        let first = cached_classpath(std::slice::from_ref(&jar), None);
        let unchanged = cached_classpath(std::slice::from_ref(&jar), None);
        assert!(Rc::ptr_eq(&first, &unchanged));

        let written = std::fs::metadata(&jar)
            .and_then(|metadata| metadata.modified())
            .expect("the archive has a modification time");
        std::fs::File::options()
            .write(true)
            .open(&jar)
            .and_then(|file| file.set_modified(written + std::time::Duration::from_secs(2)))
            .expect("the archive is rewritten");
        let rewritten = cached_classpath(std::slice::from_ref(&jar), None);
        assert!(!Rc::ptr_eq(&first, &rewritten));
    }

    #[test]
    #[should_panic(expected = "the compile failed")]
    fn a_panicking_compile_fails_the_calling_test_with_its_message() {
        on_compiler_thread(|| panic!("the compile failed"));
    }
}
