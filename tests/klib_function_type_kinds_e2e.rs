//! Function type kinds on declarations read from KLIBs. It needs the Native stdlib KLIB, which
//! this target's lanes provision.

use crate::common;
use crate::composable_kind::{compose_reference_errors, diagnostics_of, ComposableKind};

/// A KLIB declares its function types with the same annotations, so the same plugin gives them the
/// same kinds there as on the JVM.
#[test]
fn a_klib_function_type_takes_the_kind_its_annotation_names() {
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable
import androidx.compose.runtime.movableContentOf

fun use(kinded: @Composable () -> Unit, plain: () -> Unit) {
    val same: @Composable () -> Unit = movableContentOf(kinded)
    val other: () -> Unit = movableContentOf(kinded)
    movableContentOf(plain)
}
";
    let jars =
        krusty::toolchain::compose_runtime_jars().expect("the Compose runtime is provisioned");
    let reference = compose_reference_errors("klib-library-kinds", PROGRAM, &jars);
    assert_eq!(reference.len(), 2, "{reference:#?}");

    let target = krusty::compilation_target::CompilationTarget::Native;
    let runtime = krusty::conformance::plugin_corpus::enabled_by("// WITH_COMPOSE")
        .find(|corpus| corpus.plugin == "compose")
        .expect("the Compose corpus is selected by its directive")
        .klib_runtime_libraries(target)
        .expect("provision the Compose runtime KLIBs");
    let inputs = common::native_backend::native_library_inputs(&runtime)
        .expect("the Native stdlib KLIB is provisioned");
    let plugins = krusty::plugins::registry::NativePlugins::default()
        .with_query_plugin(std::sync::Arc::new(ComposableKind));
    let diagnostics = common::on_compiler_thread(|| {
        let libraries = krusty::klib_libraries::KlibLibraries::open(&inputs)
            .expect("open the Native analysis KLIBs");
        let provider =
            krusty::frontend::PlatformProvider::new(target, Box::new(libraries.for_compilation()))
                .with_native_plugins(plugins);
        diagnostics_of(provider, &[PROGRAM])
    });
    assert_eq!(diagnostics, reference);
}
