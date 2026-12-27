//! PLATFORM-SPECIFIC: the published kotlinx-coroutines 1.11.0 Native KLIB, whose atomicfu
//! transformation ran in Kotlin 2.2.0.
//!
//! That transformation serialized types it never substituted: `LockFreeTaskQueueCore`'s
//! `atomicArrayOfNulls<Any?>(capacity)` field is typed `AtomicArray<T>` with `AtomicArray`'s own
//! `T`, its constructor call is typed the same way while its class argument is `Any?`, and the
//! `arrayOfNulls<Any?>` call it passes is typed `Array<T?>` with `arrayOfNulls`'s own `T`. Kotlin
//! 2.4.21 writes the substituted types, so only the published library reproduces the shape. A
//! consumer of the library still links and runs those bodies; kotlinc-native reads each such type
//! parameter as its erasure.
//!
//! The same transformation generated a `loop` helper per class whose atomic field it loops on.
//! `LockFreeLinkedListNode.loop$atomicfu$NATIVE_PROPERTY_REF$Any` types the `Function0.invoke`
//! call that yields its property reference by `Function0`'s own `R`, the `atomicGetField` read and
//! the local holding it by the intrinsic's own `T`, and the `Function1.invoke` call by
//! `Function1`'s own `R`, and its caller passes a `(LockFreeLinkedListNode) -> Unit` lambda as
//! the `(Any?) -> Unit` action. kotlinc-native adapts each use by the erasure of both types: the
//! lambda crosses as the `Function1` it is, and the reference the handler returns is the value
//! the field intrinsic accesses. Running that program also reaches `kotlin.native.identityHashCode`
//! (through `hexAddress` in `LockFreeLinkedListNode.toString`), which krusty's Native backend does
//! not realize yet, so its krusty side is pinned where the KLIB bodies are lowered: every body
//! lowers and the expanded loop accesses the field its handler designates.
//!
//! `LockFreeTaskQueueCore.update$atomicfu$NATIVE_PROPERTY_REF$Long` reads its `Long` field into a
//! local typed by `atomicGetField`'s own `T`, passes that `Any?` to its `(Long) -> Long` action and
//! compares-and-sets the field with it. kotlinc-native's `useAs` casts each such use to the type
//! it expects, the cast Kotlin 2.4.21 serializes there itself; `close` runs through it.
//!
//! `LockFreeTaskQueue.size` calls a member of the generic `LockFreeTaskQueueCore` on the `Any?` its
//! `atomicGetField` read returns, cast to `Any?` and given no cast to the class; kotlinc-native reads
//! the reference as the class. Running that program also reaches a vtable entry (`withState`) the
//! Native backend does not realize yet, so its krusty side is pinned where the KLIB bodies are
//! lowered: each body lowers and the size reads the two fields it designates.

use crate::common;
use crate::klib_atomic_fields_e2e::AtomicFieldProbe;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const QUEUE: &str = r#"import kotlinx.coroutines.internal.LockFreeTaskQueueCore

fun queue(): Any = LockFreeTaskQueueCore<String>(8, false)

fun box(): String = if (queue() is LockFreeTaskQueueCore<*>) "OK" else "fail: not a queue"

fun main() {
    print(box())
}
"#;

const LIST: &str = r#"@file:OptIn(kotlinx.coroutines.InternalCoroutinesApi::class)

import kotlinx.coroutines.internal.LockFreeLinkedListHead
import kotlinx.coroutines.internal.LockFreeLinkedListNode

fun box(): String {
    val head = LockFreeLinkedListHead()
    val node = LockFreeLinkedListNode()
    if (!head.addLast(node, 0)) return "fail: not added"
    return if (head.nextNode === node && node.prevNode === head) "OK" else "fail: not linked"
}

fun main() {
    print(box())
}
"#;

const CLOSE: &str = r#"import kotlinx.coroutines.internal.LockFreeTaskQueueCore

fun box(): String {
    val queue = LockFreeTaskQueueCore<String>(8, false)
    if (!queue.close()) return "fail: not closed"
    return if (queue.close()) "OK" else "fail: closed twice"
}

fun main() {
    print(box())
}
"#;

const SIZE: &str = r#"@file:OptIn(kotlinx.coroutines.InternalCoroutinesApi::class)

import kotlinx.coroutines.internal.LockFreeTaskQueue

fun box(): String {
    val queue = LockFreeTaskQueue<String>(false)
    return if (queue.size == 0) "OK" else "fail: size ${queue.size}"
}

fun main() {
    print(box())
}
"#;

const POOL: &str = r#"@file:OptIn(kotlinx.coroutines.InternalCoroutinesApi::class)

import kotlinx.coroutines.internal.OnDemandAllocatingPool

fun box(): String {
    val pool = OnDemandAllocatingPool<String>(2) { "item$it" }
    return if (pool.stateRepresentation().isNotEmpty()) "OK" else "fail: empty"
}

fun main() {
    print(box())
}
"#;

const SEMAPHORE: &str = r#"import kotlinx.coroutines.sync.Semaphore

fun box(): String {
    val semaphore = Semaphore(1)
    return if (semaphore.tryAcquire() && !semaphore.tryAcquire()) "OK" else "fail: tryAcquire"
}

fun main() {
    print(box())
}
"#;

const MUTEX: &str = r#"import kotlinx.coroutines.*
import kotlinx.coroutines.sync.*

fun box(): String {
    var counter = 0
    val mutex = Mutex()
    runBlocking {
        repeat(2) {
            launch {
                repeat(100) {
                    mutex.withLock {
                        counter++
                        yield()
                    }
                }
            }
        }
    }
    return if (counter == 200 && !mutex.isLocked) "OK" else "fail: $counter ${mutex.isLocked}"
}

fun main() {
    print(box())
}
"#;

/// `SemaphoreAndMutexImpl.<init>` fills its head and tail with a `SemaphoreSegment` whose field is
/// the legacy `AtomicArray<T>`: a class of the library itself, not a body, names the foreign
/// formal. A callable reference in a member's body names that private class in its wrapper's
/// parameters, which the body's header names as the body does. The program builds and runs.
#[test]
fn a_callable_reference_wrapper_of_a_library_body_names_a_class_private_to_the_library() {
    let Some(compilation) = Compilation::against_coroutines(SEMAPHORE) else {
        return;
    };
    compilation.with_platform_posix().expect_ok("Semaphore");
}

/// Two coroutines lock one `Mutex` and suspend inside `withLock`. The library's
/// `suspendCancellableCoroutine` is an inline function whose block lambda belongs to its template
/// only, so the target declares no thunk for that function value. The program builds and runs.
#[test]
fn two_coroutines_lock_a_published_mutex() {
    let Some(compilation) = Compilation::against_coroutines(MUTEX) else {
        return;
    };
    compilation.with_platform_posix().expect_ok("Mutex");
}

#[test]
fn a_legacy_atomic_array_constructor_reads_its_type_parameters_as_their_erasure() {
    let Some(compilation) = Compilation::against_coroutines(QUEUE) else {
        return;
    };
    compilation.expect_ok("LegacyAtomicArray");
}

#[test]
fn a_legacy_atomicfu_loop_adapts_its_erased_values_to_their_uses() {
    let Some(compilation) = Compilation::against_coroutines(LIST) else {
        return;
    };
    let field = |name: &str, operation: &str| {
        (
            "kotlinx.coroutines.internal.LockFreeLinkedListNode".to_owned(),
            name.to_owned(),
            operation.to_owned(),
        )
    };
    // Every access of the node's members the program reaches, in the order the unit holds them,
    // `finishAdd`'s expanded `loop` among them: each resolved to the field it designates.
    let expected = vec![
        field("_prev$volatile", "Load"),
        field("_next$volatile", "Load"),
        field("_next$volatile", "CompareAndSet"),
        field("_prev$volatile", "Load"),
        field("_next$volatile", "Load"),
        field("_prev$volatile", "CompareAndSet"),
        field("_next$volatile", "CompareAndSet"),
        field("_prev$volatile", "Load"),
        field("_prev$volatile", "Load"),
        field("_removedRef$volatile", "Load"),
        field("_removedRef$volatile", "Store"),
        field("_removedRef$volatile", "Store"),
        field("_prev$volatile", "Store"),
        field("_next$volatile", "Store"),
        field("_next$volatile", "CompareAndSet"),
        field("_prev$volatile", "CompareAndSet"),
        field("_prev$volatile", "Load"),
        field("_prev$volatile", "CompareAndSet"),
    ];
    assert_eq!(compilation.atomic_fields(), expected);
}

/// A krusty compilation of `main`, a friend of the published coroutines library, whose program
/// kotlinc-native has built and run to print OK.
pub(crate) struct Compilation {
    root: std::path::PathBuf,
    pub(crate) target: krusty_native::NativeTarget,
    coroutines: std::path::PathBuf,
    atomicfu: std::path::PathBuf,
    platform: Option<std::path::PathBuf>,
    main: &'static str,
    platform_posix: bool,
}

impl Compilation {
    /// `None` without a Native distribution.
    pub(crate) fn against_coroutines(main: &'static str) -> Option<Self> {
        let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from)
        else {
            assert!(
                std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
                "Native distribution required"
            );
            return None;
        };
        let target = krusty_native::NativeTarget::host().expect("host Native target");
        let konan = target
            .konan_name()
            .expect("the host is a Kotlin/Native target")
            .replace('_', "");
        let coroutines = krusty::toolchain::ensure_maven_artifact(
            "org.jetbrains.kotlinx",
            &format!("kotlinx-coroutines-core-{konan}"),
            "1.11.0",
            "klib",
        )
        .expect("provision the published kotlinx-coroutines 1.11.0 KLIB");
        let atomicfu =
            krusty::toolchain::atomicfu_klib(krusty::compilation_target::CompilationTarget::Native)
                .expect("provision the atomicfu runtime KLIB")
                .expect("Native has an atomicfu runtime KLIB");
        assert_eq!(
            common::kotlinc_native_friend_program_against(&[&coroutines, &atomicfu], &[0], main),
            "OK",
            "unexpected kotlinc-native result"
        );
        Some(Self {
            root,
            target,
            coroutines,
            atomicfu,
            platform: None,
            main,
            platform_posix: false,
        })
    }

    /// The same compilation linking the platform `posix` library, which the library's own bodies
    /// call (`pthread_cond_init` of its native mutex), as krusty's carried library replaces it.
    pub(crate) fn with_platform_libraries(mut self) -> Self {
        self.platform = Some(
            self.root
                .join("klib/platform/linux_x64/org.jetbrains.kotlin.native.platform.posix"),
        );
        self
    }

    /// Emit the program through `backend`, requiring no diagnostic.
    pub(crate) fn emit<B: krusty::backend::Backend>(
        &self,
        backend: &B,
    ) -> Vec<krusty::backend::Artifact> {
        let mut inputs = vec![
            KlibLibraryInput::platform_stdlib(
                self.root.join("klib/common/stdlib"),
                KlibStdlibSemantics::Native,
            ),
            KlibLibraryInput::friend(self.coroutines.clone()),
            KlibLibraryInput::dependency(self.atomicfu.clone()),
        ];
        let libraries = match &self.platform {
            None => {
                KlibLibraries::open(&inputs).expect("read the coroutines library's declarations")
            }
            Some(posix) => {
                inputs.push(KlibLibraryInput::dependency(posix.clone()));
                let platform = krusty_native::PlatformLibraries::prebuilt(
                    krusty::kotlin_version::environment_release(),
                    self.target,
                )
                .expect("the carried platform libraries");
                krusty_native::NativeKlibInputs::open_with_platform(
                    &inputs,
                    self.target,
                    krusty::klib_libraries::KlibSignatureLink::default(),
                    &platform,
                )
                .map(krusty_native::NativeKlibInputs::into_parts)
                .expect("read the coroutines library's declarations")
                .0
            }
        };
        let mut diags = DiagSink::new();
        let analysis = krusty::frontend::analyze_source_set_streaming(
            &[krusty::source::SourceInput::kotlin(self.main).with_file_stem("Main")],
            krusty::frontend::PlatformProvider::new(
                krusty::compilation_target::CompilationTarget::Native,
                Box::new(libraries.for_compilation()),
            ),
            &krusty::features::Session::new(krusty::features::LangFeatures::new(), "consumer"),
            &mut diags,
        );
        let artifacts =
            krusty::compiler::emit_analyzed(analysis, &["Main".to_owned()], backend, &mut diags);
        (
            artifacts,
            diags.diags.iter().map(|diag| diag.msg.clone()).collect(),
        )
    }

    fn emit<B: krusty::backend::Backend>(&self, backend: &B) -> Vec<krusty::backend::Artifact> {
        let (artifacts, diagnostics) = self.emit_with_diagnostics(backend);
        assert_eq!(diagnostics, Vec::<String>::new());
        artifacts
    }

    /// Every atomic field operation the dependency bodies lower to, as
    /// `(class, field, operation)` in the order the units hold them.
    fn atomic_fields(&self) -> Vec<(String, String, String)> {
        let probe = AtomicFieldProbe::new(self.target);
        self.emit(&probe);
        probe.seen.into_inner().unwrap()
    }

    /// Build and run the program with krusty, requiring it to print OK as kotlinc-native's does.
    fn expect_ok(&self, stem: &str) {
        let backend = krusty_native::CraneliftBackend::new(self.target).verified();
        let objects = self
            .emit(&backend)
            .into_iter()
            .filter_map(|(name, bytes)| name.ends_with(".o").then_some(bytes))
            .collect::<Vec<_>>();
        assert!(!objects.is_empty());
        let image = krusty_native::link_program(
            &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
            self.target,
        )
        .unwrap();
        let output = common::native_backend::run_native_image(&image, stem, &[], &[])
            .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
        assert!(
            output.status.success(),
            "Native consumer: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8(output.stdout).unwrap(), "OK");
        assert_eq!(output.stderr, Vec::<u8>::new());
    }
}

#[test]
fn a_legacy_atomicfu_update_casts_its_erased_value_to_its_primitive_use() {
    let Some(compilation) = Compilation::against_coroutines(CLOSE) else {
        return;
    };
    compilation.expect_ok("LegacyAtomicUpdate");
}

#[test]
fn a_legacy_atomicfu_read_of_a_reference_field_is_the_receiver_of_a_generic_member() {
    let Some(compilation) = Compilation::against_coroutines(SIZE) else {
        return;
    };
    let load = |class: &str, field: &str| {
        (
            format!("kotlinx.coroutines.internal.{class}"),
            field.to_owned(),
            "Load".to_owned(),
        )
    };
    assert_eq!(
        compilation.atomic_fields(),
        vec![
            load("LockFreeTaskQueue", "_cur$volatile"),
            load("LockFreeTaskQueueCore", "_state$volatile"),
        ]
    );
}

#[test]
fn a_legacy_atomicfu_read_mapped_to_its_type_parameter_is_a_value_of_the_erased_list() {
    let Some(compilation) = Compilation::against_coroutines(POOL) else {
        return;
    };
    compilation.expect_ok("LegacyAtomicPool");
}
