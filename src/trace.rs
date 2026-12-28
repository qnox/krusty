//! Opt-in compiler tracing — **zero cost unless built with `--features trace`**.
//!
//! Diagnostics in compiler code go through [`trace_compiler!`], never `eprintln!`/`println!`/`dbg!`
//! (the differential harness parses stdout/stderr, so stray prints can corrupt it).
//!
//! # Enabling
//! Tracing is gated by the `trace` cargo feature, which is **off by default** — every trace site then
//! compiles to nothing (the args are still type-checked but dead-code-eliminated, so locals used only
//! for tracing don't warn). To diagnose:
//! ```text
//! cargo build --features trace --bin krusty           # or: cargo test --features trace …
//! KRUSTY_TRACE=all ./target/debug/krusty …            # all categories
//! KRUSTY_TRACE=resolve,suspend ./target/debug/krusty … # a comma-separated subset
//! ```
//! With the feature on, a disabled category costs one read of a process-once-cached env decision.
//!
//! # Categories
//! The category is the first macro argument (a string literal). The canonical set — keep new sites to
//! these so `KRUSTY_TRACE=<cat>` stays predictable (see [`CATEGORIES`]):
//! - `resolve` — name/overload/type resolution in the checker.
//! - `name_type` — lexical/implicit-receiver inputs to a bare-name type decision.
//! - `diagnostic` — the exact file/span and message at the point a diagnostic is emitted.
//! - `callable_ref` — callable-reference expectation and selection.
//! - `expected_call` — expected-result inference between nested selected calls.
//! - `revisit` — the first repeated checker visit to each expression id; use this to find duplicate
//!   semantic traversal instead of masking it with a scope/type cache.
//! - `package_lookup` — package-prefix catalog decisions during qualified-name resolution.
//! - `lower` — frontend-to-IR lowering decisions and bail reasons.
//! - `suspend` — coroutine / suspend-function lowering (`jvm/suspend.rs`).
//! - `value_classes` — inline/value-class transform (`jvm/value_classes.rs`).
//! - `splice` — inline-function bytecode splicing (`jvm/ir_emit.rs`).
//! - `cache` — classpath cache hit-rate summary (`jvm/classpath.rs`), emitted once at end of a run.
//! - `bytecode` — bytecode rewrites of a finished method (`jvm/classfile/method_rewrite.rs`), and the
//!   node list of a method before each cleanup pass (`jvm/bytecode_passes/pipeline.rs`).
//! - `slots` — local-slot releases that break the frame's stack discipline
//!   (`jvm/ir_emit/frame_map.rs`).
//! - `native` — native lowering decisions (`native/codegen/lower.rs`).
//! - `class_tables` — the shared class dispatch tables (`backend/class_tables`).
//! - `override` — inherited override status/visibility publication (`resolve/override_plans.rs`).
//! - `phase` — wall time of each Native compile stage (`krusty-native/src/compiler_tool.rs`).

/// The canonical trace categories (see the module docs). Listed here so the set is discoverable in one
/// place; `KRUSTY_TRACE=all` enables every category regardless.
pub const CATEGORIES: &[&str] = &[
    "resolve",
    "name_type",
    "diagnostic",
    "callable_ref",
    "expected_call",
    "revisit",
    "package_lookup",
    "lower",
    "suspend",
    "value_classes",
    "splice",
    "cache",
    "bytecode",
    "slots",
    "native",
    "class_tables",
    "override",
    "phase",
];

/// A wall-clock reading for the `phase` category. Without the `trace` feature it holds nothing and
/// never reads the clock, so a timer costs nothing in a build that cannot print it.
#[derive(Clone, Copy)]
pub struct Stopwatch {
    #[cfg(feature = "trace")]
    started: std::time::Instant,
}

impl Stopwatch {
    pub fn start() -> Self {
        Self {
            #[cfg(feature = "trace")]
            started: std::time::Instant::now(),
        }
    }

    pub fn elapsed(&self) -> std::time::Duration {
        #[cfg(feature = "trace")]
        {
            self.started.elapsed()
        }
        #[cfg(not(feature = "trace"))]
        {
            std::time::Duration::ZERO
        }
    }
}

#[cfg(feature = "trace")]
mod imp {
    use std::sync::OnceLock;

    static TRACE: OnceLock<Option<Vec<String>>> = OnceLock::new();

    /// The configured category list, parsed once from `KRUSTY_TRACE`. `None` ⇒ tracing off.
    fn configured() -> &'static Option<Vec<String>> {
        TRACE.get_or_init(|| {
            let raw = std::env::var("KRUSTY_TRACE").ok()?;
            let cats: Vec<String> = raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            (!cats.is_empty()).then_some(cats)
        })
    }

    /// Whether `category` (or `all`) is enabled. Reads the cached decision; no allocation/formatting.
    pub fn enabled(category: &str) -> bool {
        configured()
            .as_ref()
            .is_some_and(|cats| cats.iter().any(|c| c == "all" || c == category))
    }

    /// Emit a formatted trace line on stderr. Only called after [`enabled`] returns true.
    pub fn emit(category: &str, args: std::fmt::Arguments<'_>) {
        eprintln!("[{category}] {args}");
    }
}

#[cfg(feature = "trace")]
pub use imp::{emit, enabled};

/// Emit a diagnostic trace line under `category` when tracing is enabled for it.
///
/// With the `trace` feature **off** (the default) this expands to nothing — the arguments are still
/// type-checked (so locals used only for tracing don't warn) but the `if false` block is
/// dead-code-eliminated, leaving zero runtime cost. With the feature **on**, the line is emitted only
/// when `KRUSTY_TRACE` selects `category` (or `all`).
#[cfg(feature = "trace")]
#[macro_export]
macro_rules! trace_compiler {
    ($category:literal, $($arg:tt)*) => {{
        if $crate::trace::enabled($category) {
            $crate::trace::emit($category, format_args!($($arg)*));
        }
    }};
}

#[cfg(not(feature = "trace"))]
#[macro_export]
macro_rules! trace_compiler {
    ($category:literal, $($arg:tt)*) => {{
        // Tracing compiled out: keep the args "used" (no unused-variable warnings) but emit no code.
        if false {
            let _ = ($category, format_args!($($arg)*));
        }
    }};
}
