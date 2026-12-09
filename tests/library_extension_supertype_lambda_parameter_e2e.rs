//! A library extension whose lambda parameter is declared as a supertype of the receiver
//! (`closeable.use { graph: Graph -> }`) keeps the receiver type for the extension's type
//! parameter: the lambda parameter bounds it from above and does not widen it past its bound.
//!
//! PLATFORM-SPECIFIC: `java.io.Closeable` is a JVM type, so this leaf pins kotlinc's bytes for the
//! `java.io.Closeable.use` extension. The portable `AutoCloseable.use` form of the same shape runs
//! on every lane in `tests/box_regressions/inlineLambdaParameterDeclaredAsReceiverSupertype.kt`.

use super::common;

const PROGRAM: &str = r#"
import java.io.Closeable

interface Graph { val size: Int }
interface CloseableGraph : Graph, Closeable

class Handle(override val size: Int) : CloseableGraph {
    var closed = false
    override fun close() { closed = true }
}

fun open(size: Int): CloseableGraph = Handle(size)

fun box(): String {
    val handle = Handle(3)
    val viaSupertype = handle.use { graph: Graph -> graph.size }
    if (viaSupertype != 3) return "fail supertype: $viaSupertype"
    if (!handle.closed) return "fail closed"
    val viaCloseable = open(4).use { closeable: Closeable -> closeable.hashCode() * 0 + 5 }
    if (viaCloseable != 5) return "fail closeable: $viaCloseable"
    val viaReceiver = open(6).use { graph: CloseableGraph -> graph.size }
    if (viaReceiver != 6) return "fail receiver: $viaReceiver"
    return "OK"
}
"#;

#[test]
fn lambda_parameter_declared_as_receiver_supertype_realizes() {
    assert_eq!(
        common::expect_box_run_with_stdlib(PROGRAM, "LibraryExtensionSupertypeLambdaParameter"),
        "OK"
    );
}

#[test]
fn closeable_use_with_supertype_parameter_matches_kotlinc_bytes() {
    let stdlib = [common::stdlib_jar()];
    let classes = common::compile_in_process_metadata_cp_module_target(
        PROGRAM,
        "LibraryExtensionSupertypeLambdaParameter",
        &stdlib,
        "main",
        None,
    )
    .expect("the program compiles");
    for (class, _) in &classes {
        common::byte_diff_against_kotlinc_cp(
            "LibraryExtensionSupertypeLambdaParameter",
            PROGRAM,
            class,
            &stdlib,
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
