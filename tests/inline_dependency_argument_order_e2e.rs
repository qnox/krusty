//! A dependency's reified inline body that builds an object from a class literal and a value
//! computed under `try`/`catch` was compiled by kotlinc with the two operands exchanged through
//! a `swap`. Copied into a caller, kotlinc's peephole trades the two loads and drops the `swap`,
//! because the end of the inlined function's frame marker does not stop it. The copy must carry
//! the same operand order.

use super::common;

const LIBRARY: &str = "\
package lib\n\
\n\
import kotlin.reflect.KClass\n\
import kotlin.reflect.KType\n\
import kotlin.reflect.typeOf\n\
\n\
class Info(val kind: KClass<*>, val type: KType?)\n\
\n\
class Holder(val label: String) {\n\
    fun take(info: Info): Any? = info.kind.simpleName ?: label\n\
}\n\
\n\
inline fun <reified T> typeOrNull(): KType? =\n\
    try {\n\
        typeOf<T>()\n\
    } catch (_: Throwable) {\n\
        null\n\
    }\n\
\n\
inline fun <reified T> infoOf(): Info = Info(T::class, typeOrNull<T>())\n\
\n\
inline fun <reified T> Holder.get(): T = take(infoOf<T>()) as T\n\
";

const CONSUMER: &str = "\
package app\n\
\n\
import lib.Holder\n\
import lib.get\n\
\n\
class Resp(val name: String)\n\
\n\
class Client(private val holder: Holder) {\n\
    fun read(): Resp = holder.get()\n\
}\n\
";

#[test]
fn a_dependency_inline_body_keeps_kotlincs_operand_order_for_a_class_literal_and_a_try_value() {
    let library = common::compile_libs_build(
        "DependencyInlineArgumentOrderLibrary",
        &[("Lib.kt", LIBRARY)],
    )
    .expect("krusty builds the dependency");
    let reference = library
        .reference_out()
        .expect("reference kotlinc builds the dependency")
        .to_path_buf();
    common::assert_classes_identical_to_kotlinc_over_own_libraries(
        "DependencyInlineArgumentOrder",
        CONSUMER,
        &["app/Client"],
        &[reference],
        &[library.krusty_out().to_path_buf()],
    );
}
