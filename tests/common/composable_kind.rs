//! What a test of the Compose function type kind compares: a query plugin registering the kind,
//! krusty's frontend diagnostics and the errors kotlinc with the Compose plugin reports.

use super::common;
use super::compiler_plugin_reference::plugin_switches;
use krusty_plugin_api::fir::{FirQueryPlugin, FunctionTypeKind, ModuleHeaders};
use krusty_plugin_api::ir::ClassName;
use krusty_plugin_api::ModuleIrRefusal;
use std::path::PathBuf;

/// The one function type kind the Compose plugin registers: `@Composable` makes a function type a
/// `ComposableFunction`.
#[derive(Debug)]
pub struct ComposableKind;

impl FirQueryPlugin for ComposableKind {
    fn sources(&self, _module: &ModuleHeaders) -> Result<(), ModuleIrRefusal> {
        Ok(())
    }

    fn function_type_kinds(&self) -> Result<Vec<FunctionTypeKind>, ModuleIrRefusal> {
        let class = |package: &str, name: &str| ClassName {
            package: package.to_string(),
            classes: vec![name.to_string()],
        };
        Ok(vec![FunctionTypeKind {
            annotation: class("androidx.compose.runtime", "Composable"),
            classifier_prefix: class("androidx.compose.runtime.internal", "ComposableFunction"),
        }])
    }

    fn sam_takes_receiver(&self, _converted: &ClassName) -> Result<bool, ModuleIrRefusal> {
        Ok(false)
    }

    fn alters_assignment(
        &self,
        _target: &ClassName,
        _writable: bool,
    ) -> Result<bool, ModuleIrRefusal> {
        Ok(false)
    }
}

pub const COMPOSABLE: &str = "\
package androidx.compose.runtime

@Target(
    AnnotationTarget.FUNCTION,
    AnnotationTarget.TYPE,
    AnnotationTarget.TYPE_PARAMETER,
    AnnotationTarget.PROPERTY_GETTER,
)
annotation class Composable
";

/// The stdlib and `library`, as one `-cp` argument.
pub fn joined_classpath(library: &[PathBuf]) -> String {
    std::iter::once(common::stdlib_jar())
        .chain(library.iter().cloned())
        .map(|entry| entry.display().to_string())
        .collect::<Vec<_>>()
        .join(":")
}

/// The errors kotlinc with its Compose plugin reports for `program`, each with its line, column
/// and whole message.
pub fn compose_reference_errors(
    fixture: &str,
    program: &str,
    library: &[PathBuf],
) -> Vec<(usize, usize, String)> {
    let scratch = common::scratch_dir()
        .expect("a scratch directory")
        .join(format!("function-type-kind-{fixture}"));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("create the fixture directory");
    let mut arguments = plugin_switches(
        "compose-compiler-plugin.jar",
        "androidx.compose.compiler.plugins.kotlin",
        &[],
    );
    let classpath = joined_classpath(library);
    arguments.extend([
        "-cp".to_string(),
        classpath,
        "-d".to_string(),
        scratch.join("out").display().to_string(),
    ]);
    // A library declares the annotation itself.
    let annotation = library.is_empty().then_some(("Composable.kt", COMPOSABLE));
    for (name, source) in annotation.into_iter().chain([("Main.kt", program)]) {
        let path = scratch.join(name);
        std::fs::write(&path, source).expect("write a fixture source");
        arguments.push(path.display().to_string());
    }
    let (_, output) = common::kotlinc_compile(&arguments).expect("the reference compiler runs");
    let mut blocks = Vec::<Vec<&str>>::new();
    for line in output.lines() {
        if line.contains(": error: ") || line.contains(": warning: ") {
            blocks.push(vec![line]);
        } else if let Some(block) = blocks.last_mut() {
            block.push(line);
        }
    }
    blocks
        .into_iter()
        .filter_map(|block| {
            let (position, first) = block[0].split_once(": error: ")?;
            let mut position = position.rsplit(':');
            let column = position.next()?.parse().expect("a column");
            let line = position.next()?.parse().expect("a line");
            // The message's further lines come before the source excerpt and its caret.
            let caret = block
                .iter()
                .rposition(|line| !line.is_empty() && line.trim().chars().all(|c| c == '^'))
                .expect("an excerpt with a caret");
            let mut message = first.to_string();
            for continued in &block[1..caret - 1] {
                message.push('\n');
                message.push_str(continued);
            }
            Some((line, column, message))
        })
        .collect()
}

/// The frontend's diagnostics for `sources` against the platform `provider` publishes.
pub fn diagnostics_of(
    provider: krusty::frontend::PlatformProvider,
    sources: &[&str],
) -> Vec<(usize, usize, String)> {
    let inputs: Vec<_> = sources
        .iter()
        .map(|source| krusty::frontend::SourceInput::kotlin(source))
        .collect();
    let mut diags = krusty::diag::DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        provider,
        &krusty::features::Session::from(krusty::features::LangFeatures::from_environment()),
        |_, _| {},
        &mut diags,
    );
    let _ = krusty::compiler::check_frontend_only(analysis, &mut diags);
    diags
        .diags
        .iter()
        .map(|d| {
            let (line, column) = krusty::diag::line_col(sources[d.file as usize], d.span.lo);
            let message = d.message(krusty::diag::DiagnosticNames::Hidden);
            (line, column, message.into_owned())
        })
        .collect()
}
