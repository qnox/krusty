//! A specialized copy of an inline function's anonymous object keeps the type parameters of the
//! function that encloses the template, so a suspend frame inside it names declared parameters on
//! every Wasm target. The program is kept here, not in `tests/box_regressions`, until the JVM
//! backend regenerates its inlined crossinline suspend lambdas the way kotlinc does, which a
//! portable regression needs to be byte-identical.

use super::*;

const SOURCE: &str = r#"// WITH_STDLIB
import kotlin.coroutines.*

interface Flow<out T> {
    suspend fun collect(collector: FlowCollector<T>)
}

fun interface FlowCollector<in T> {
    suspend fun emit(value: T)
}

inline fun <T> unsafeFlow(crossinline block: suspend FlowCollector<T>.() -> Unit): Flow<T> {
    return object : Flow<T> {
        override suspend fun collect(collector: FlowCollector<T>) {
            collector.block()
        }
    }
}

inline fun <T, R> Flow<T>.unsafeTransform(
    crossinline transform: suspend FlowCollector<R>.(value: T) -> Unit
): Flow<R> = unsafeFlow {
    collect { value -> return@collect transform(value) }
}

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = "init"
    builder {
        unsafeFlow { emit("O") }
            .unsafeTransform<String, String> { emit(it + "K") }
            .collect { result = it }
    }
    return result
}
"#;

#[test]
fn specialized_template_object_frame_names_the_template_type_parameters() {
    let stem = "suspendInlineTemplateObjectKeepsTemplateTypeParameter";
    super::super::box_reference_classes::checked_box(SOURCE, stem)
        .expect("the exact Kotlin compiler must run the fixture");
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        if !focused_wasm_lane_available(&lane, stem) {
            return;
        }
        let backend = lane
            .backend(SOURCE)
            .expect("the fixture's compiler options");
        let program = box_lane::compile(
            &[(format!("{stem}.kt"), SOURCE.to_string())],
            SOURCE,
            lane.test_target(),
            &backend,
            "box",
            DECLINE_PREFIX,
        )
        .unwrap_or_else(|outcome| panic!("{stem} on {}: {outcome:?}", target.name()));
        let directory =
            std::env::temp_dir().join(format!("{stem}-{}-{}", target.name(), std::process::id()));
        std::fs::create_dir_all(&directory).expect("create the case directory");
        for (name, bytes) in &program.artifacts {
            std::fs::write(directory.join(name), bytes).expect("write an artifact");
        }
        let output = Command::new("node")
            .arg("--no-warnings")
            .arg(directory.join("box.mjs"))
            .output()
            .expect("run the module");
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(
            (
                output.status.success(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ),
            (
                true,
                format!("{}OK", krusty::backend::BOX_RESULT_FRAME),
                String::new(),
            ),
            "{stem} on {}",
            target.name()
        );
    }
}
