//! Exact diagnostic parity for a serializable element whose type has no serializer.
//!
//! kotlinc's serialization plugin reports it in its FIR checker (`SERIALIZER_NOT_FOUND`), at the
//! type the source writes. krusty let such a class through to the backend, which declined the file
//! with an unspecialized plugin placeholder at `1:1` instead.

use std::path::PathBuf;

use super::common;

/// Constructor and body properties, type arguments at any depth, inferred and aliased types, and
/// every way a type can have a serializer. `Late`'s checker stops at its `@Contextual` property.
const MODEL: &str = "@file:UseContextualSerialization(Looked::class)

import kotlinx.serialization.*

class Plain
class Looked
class Generic<T>(val value: T)
object Alone
abstract class Open
interface Marker
enum class Level { LOW }
typealias Plains = List<Plain>
typealias Listed<T> = List<T>

@Serializable
class Wrapper<T>(val value: T)

@Serializable
class Numbered<T : Number>(val value: T)

@Serializable
class Marked<T : Marker>(val value: T)

@Serializable
sealed class Choice<T>

@Serializable
abstract class Shape<T>

interface Sink<T>

typealias Annotated = @Contextual Plain
typealias AnnotatedList = List<@Contextual Plain>

@Serializable
class Stars(
    val wrapped: Wrapper<*>,
    val numbered: Numbered<*>,
    val marked: Marked<*>,
    val choice: Choice<*>,
    val shape: Shape<*>,
    val sink: Sink<*>,
    val mapped: Map<*, *>,
    val array: Array<*>,
    val projected: Wrapper<out Any>,
    val typed: Choice<Plain>,
    val aliased: Annotated,
    val listed: AnnotatedList,
    val inside: List<Annotated>,
)

@Serializable
class Properties(
    val direct: Plain,
    val nullable: Plain?,
    val listed: List<Plain>,
    val mapped: Map<Plain, Plain?>,
    val generic: Generic<Int>,
    val outer: Generic<Plain>,
    val wrapped: Wrapper<Wrapper<Plain>>,
    val array: Array<Plain>,
    val any: Any,
    val alone: Alone,
    val open: Open,
    val star: List<*>,
    val pair: Pair<Plain, Int>,
    val number: Number,
    val aliased: Plains,
    val expanded: Listed<Plain>,
    val looked: Looked,
    val level: Level,
    val marker: Marker,
    val callback: (Int) -> Plain,
    val unit: Unit,
    val bytes: ByteArray,
    val inside: List<@Contextual Plain>,
    val nested: Wrapper<@Contextual Plain>,
    @Transient val cache: Plain = Plain(),
) {
    var body: Plain? = null
    val inferred = Plain()
    private val hidden = Generic(1)
    val written: List<Plain> = emptyList()
    val computed: Plain get() = Plain()
    val lazily: Plain by lazy { Plain() }
}

@Serializable
class Bounded<T : Plain>(val value: T, val boxed: Generic<Generic<T?>>?)

@Serializable
abstract class Base(val plain: Plain)

@Serializable
class Late(val first: Plain, @Contextual val second: Plain, val third: Plain) {
    var fourth: Plain? = null
}

@Serializable
object Singleton {
    val plain = Plain()
}

typealias Named<V> = Map<String, V>
typealias Swapped<V, K> = Map<K, V>
typealias Fixed = List<Plain>
typealias Direct = Plain
typealias Holds<V> = Map<Plain, List<V>>
typealias Ctx = @Contextual Plain
typealias Kept<V> = List<@Contextual V>

@Serializable
class Aliases(
    val byName: Named<Plain>,
    val swapped: Swapped<Plain, String>,
    val fixed: Fixed,
    val direct: Direct,
    val nested: List<Fixed>,
    val below: Named<List<Plain>>,
    val holds: Holds<Int>,
    val star: Holds<Plain>,
    val ctx: Ctx,
    val ctxList: List<Ctx>,
    val kept: Kept<Plain>,
    val keptNamed: Named<Ctx>,
    val projected: Named<out Plain>,
    val twice: Holds<Swapped<Plain, Int>>,
) {
    val inferred = listOf(Plain())
    var declared: Named<Plain>? = null
}

fun local() {
    @Serializable
    class Local(val a: @Contextual Plain, val b: Ctx, val c: Plain, val d: Named<Plain>)
}
";

fn plugin_switch() -> String {
    let plugin = common::kotlinc_lib_dir()
        .expect("the reference kotlinc distribution is provisioned")
        .join("kotlinx-serialization-compiler-plugin.jar");
    format!("-Xplugin={}", plugin.display())
}

fn classpath() -> Vec<PathBuf> {
    vec![
        common::stdlib_jar(),
        krusty::toolchain::serialization_core_jar()
            .expect("the serialization core runtime is provisioned"),
    ]
}

#[test]
fn an_element_type_with_no_serializer_is_rejected_like_kotlinc() {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Model.kt", MODEL)],
        &classpath(),
        &[plugin_switch()],
    );
    let render = |errors: Vec<common::CompilerError>| {
        errors
            .into_iter()
            .map(|error| {
                format!(
                    "{}:{}:{}: {}",
                    error.file, error.line, error.column, error.message
                )
            })
            .collect::<Vec<_>>()
    };
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_ne!(result.reference_code, 0, "kotlinc accepted the fixture");
    assert_ne!(result.krusty_code, 0, "krusty accepted the fixture");
    let mut krusty = common::compiler_errors(&result.krusty_stderr);
    krusty.extend(common::compiler_errors(&result.krusty_stdout));
    assert_eq!(render(krusty), kotlinc);
}
