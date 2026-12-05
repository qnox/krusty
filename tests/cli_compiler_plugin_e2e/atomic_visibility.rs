//! Atomicfu's declaration checks agree with the official plugin before representation lowering.

use super::common;

#[test]
fn checked_atomic_value_parameters_follow_the_reference_release() {
    use krusty::kotlin_version::KotlinVersion;

    let source = r#"import kotlinx.atomicfu.AtomicInt
import kotlinx.atomicfu.AtomicIntArray
import kotlinx.atomicfu.AtomicRef

typealias Cell = AtomicInt
fun explicit(value: AtomicInt, nullable: AtomicInt?, viaAlias: Cell, refs: AtomicRef<String>, array: AtomicIntArray) {}
fun generic(wrapped: List<AtomicInt>, values: Array<AtomicInt>, vararg rest: AtomicInt) {}
class Construct(value: AtomicInt) {
    constructor(other: AtomicInt, token: Int) : this(other)
}
fun lambda() = { value: AtomicInt -> 0 }
fun anonymous() = fun(value: AtomicInt): Int { return 0 }
context(bound: AtomicInt)
fun contextual() {}

fun anonymousContext() = context(atomic: AtomicInt, ordinary: String) fun() {}
inline fun factory(): (AtomicInt) -> Int = { inlineValue: AtomicInt -> 0 }
fun defaulted(action: (AtomicInt) -> Int = { defaultValue: AtomicInt -> 0 }) {}
"#;
    let plugin = krusty::toolchain::atomicfu_compiler_plugin_jar()
        .expect("the atomicfu compiler plugin is provisioned");
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Parameters.kt", source)],
        &[
            krusty::toolchain::atomicfu_runtime_jar().expect("the atomicfu runtime is provisioned"),
            common::stdlib_jar(),
        ],
        &[format!("-Xplugin={}", plugin.display())],
    );
    let (exit, errors) = common::for_reference(&[
        (KotlinVersion::V2_4_21, (0, 0)),
        (KotlinVersion::V2_5_0, (1, 13)),
    ]);
    assert_eq!(result.reference_code, exit, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, exit, "{}", result.krusty_stderr);
    let diagnostics = common::rendered_error_blocks(&result.reference_stderr, true);
    assert_eq!(diagnostics.len(), errors);
    assert!(common::rendered_error_blocks(&result.krusty_stdout, false).is_empty());
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        diagnostics
    );
}

#[test]
fn atomic_publication_uses_checked_visibility_annotations_and_exact_declaration_sites() {
    let source = r#"package probe
import kotlinx.atomicfu.atomic
import kotlin.PublishedApi as Exposed

annotation class PublishedApi

class PublicOwner {
    val implicit = atomic(0)
    public val explicit = atomic(0L)
    @kotlin.PublishedApi
    internal val published = atomic(0)
    @Exposed internal val aliased = atomic(0)
    @PublishedApi internal val decoy = atomic(0)
    public var mutable = atomic(0)
    public val boolean = atomic(false)
}
open class ProtectedOwner {
    protected val guarded = atomic(0)
}
@kotlin.PublishedApi internal class PublishedOwner {
    val member = atomic(0)
}
val top = atomic(0)
class ConstructorOwner(val atomic: kotlinx.atomicfu.AtomicInt)
class ExplicitConstructorOwner(public var atomic: kotlinx.atomicfu.AtomicInt)
internal class InternalOwner {
    val allowed = atomic(0)
    @kotlin.PublishedApi internal val alsoAllowed = atomic(0)
    class Nested { val exposed = atomic(0) }
}
private class PrivateOwner {
    val allowed = atomic(0L)
    @kotlin.PublishedApi internal val alsoAllowed = atomic(0)
}
fun localOwner() {
    class Local { val allowed = atomic(0) }
}
"#;
    let plugin = krusty::toolchain::atomicfu_compiler_plugin_jar()
        .expect("the atomicfu compiler plugin is provisioned");
    let result = common::compiler_diagnostics_with_shared_args(
        &[("AtomicVisibility.kt", source)],
        &[
            krusty::toolchain::atomicfu_runtime_jar().expect("the atomicfu runtime is provisioned"),
            common::stdlib_jar(),
        ],
        &[format!("-Xplugin={}", plugin.display())],
    );
    common::expect_identical_rejection(&result, "atomic publication");
    use krusty::kotlin_version::KotlinVersion;
    assert_eq!(
        common::compiler_errors(&result.reference_stderr).len(),
        common::for_reference(&[(KotlinVersion::V2_4_21, 14), (KotlinVersion::V2_5_0, 15)])
    );
    let expected = common::rendered_error_blocks(&result.reference_stderr, true);
    assert!(
        !expected.is_empty(),
        "the official plugin emits complete diagnostics"
    );
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stdout, false),
        Vec::<String>::new()
    );
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        expected
    );
}

#[test]
fn atomic_publication_respects_the_reference_releases_enclosing_visibility() {
    let source = r#"package probe

import kotlinx.atomicfu.atomic

internal class Hidden {
    class Middle { class Inner { val hidden = atomic(0) } }
    @PublishedApi internal class PublishedChild { val underHidden = atomic(0) }
}

@PublishedApi internal class Exported {
    class Middle { class Inner { val visible = atomic(0) } }
}

class `Dollar$Parent` {
    internal class Middle { class Inner { val hidden = atomic(0) } }
}

val sentinel = atomic(0)
"#;
    let plugin = krusty::toolchain::atomicfu_compiler_plugin_jar()
        .expect("the atomicfu compiler plugin is provisioned");
    let result = common::compiler_diagnostics_with_shared_args(
        &[("NestedAtomicVisibility.kt", source)],
        &[
            krusty::toolchain::atomicfu_runtime_jar().expect("the atomicfu runtime is provisioned"),
            common::stdlib_jar(),
        ],
        &[format!("-Xplugin={}", plugin.display())],
    );
    common::expect_identical_rejection(&result, "nested atomic publication");
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        common::rendered_error_blocks(&result.reference_stderr, true)
    );
}
