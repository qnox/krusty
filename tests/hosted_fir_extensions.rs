//! kotlinc's frontend plugins running as their own jars in krusty's plugin host, where krusty's
//! frontend asks their FIR extensions what its native passes would decide themselves. Every class
//! krusty emits must equal kotlinc's byte for byte, and `box()` must return `OK`.

use super::assignment_program;
use super::box_jvm_compile::{compile_box_case, HOSTED_PLUGINS, PLUGIN_ARGS};
use super::common;
use super::compiler_plugin_reference::{
    classes_in, kotlinc_plugin_jar, plugin_switches, PluginFixture,
};
use super::sam_with_receiver_program;
use krusty_plugin_api::fir::{FirQueryPlugin, FunctionTypeKind, ModuleHeaders};
use krusty_plugin_api::ir::ClassName;
use krusty_plugin_api::ModuleIrRefusal;
use std::path::PathBuf;

/// One program compiled by both compilers with the plugin `jar`, krusty running it in its host.
struct Hosted<'a> {
    fixture: &'a str,
    jar: &'a str,
    plugin_id: &'a str,
    option: &'a str,
    program: &'a str,
    library: Option<PathBuf>,
}

impl Hosted<'_> {
    fn matches_kotlinc(self) {
        let Hosted {
            fixture,
            jar,
            plugin_id,
            option,
            program,
            library,
        } = self;
        let arguments = format!(
            "-Xplugin={} -P plugin:{plugin_id}:{option}",
            kotlinc_plugin_jar(jar).display()
        );
        // Both compilers read the same file: the directives are comments to kotlinc, and they count
        // in the line numbers.
        let source = format!("//{HOSTED_PLUGINS}\n{PLUGIN_ARGS} {arguments}\n{program}");
        let library: Vec<PathBuf> = library.into_iter().collect();
        let reference = PluginFixture::new(fixture).kotlinc(
            "main",
            &[("Main.kt", &source)],
            &library,
            &plugin_switches(jar, plugin_id, &[option]),
        );
        let mut classpath = vec![common::stdlib_jar()];
        classpath.extend(library);

        let jdk = common::jdk_modules();
        let compiled = compile_box_case(&source, "Main", &classpath, Some(&jdk), &|_| {})
            .unwrap_or_else(|failure| panic!("krusty rejected the program: {failure:?}"));

        let mut actual = compiled.flat;
        actual.sort_by(|left, right| left.0.cmp(&right.0));
        let expected = classes_in(&reference);
        assert_eq!(
            actual.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            expected.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            "krusty emitted a different class set"
        );
        for ((name, actual), (_, expected)) in actual.iter().zip(&expected) {
            assert!(actual == expected, "{name}.class differs from kotlinc's");
        }
        let box_class = common::find_box_class(&actual).expect("a class declaring box()");
        assert_eq!(
            common::run_box(&actual, &box_class, &classpath).as_deref(),
            Some("OK")
        );
    }
}

/// sam-with-receiver's `FirSamConversionTransformer`, over Java and Kotlin interfaces: the classpath
/// ones and the module's own.
#[test]
fn a_hosted_sam_conversion_transformer_gives_the_receiver_like_kotlinc() {
    Hosted {
        fixture: "hosted-sam-with-receiver",
        jar: "sam-with-receiver-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.samWithReceiver",
        option: "annotation=j.WithReceiver",
        program: sam_with_receiver_program::MAIN,
        library: Some(sam_with_receiver_program::java_library()),
    }
    .matches_kotlinc();
}

/// assignment's `FirAssignExpressionAlterer` over the module's own annotated classes, their
/// supertypes included.
#[test]
fn a_hosted_assignment_alterer_calls_assign_like_kotlinc() {
    Hosted {
        fixture: "hosted-assignment",
        jar: "assignment-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.assignment",
        option: "annotation=k.Assignable",
        program: assignment_program::KOTLIN_MAIN,
        library: None,
    }
    .matches_kotlinc();
}

/// The same alterer over a classpath class: a final Java field and a getter without a setter.
#[test]
fn a_hosted_assignment_alterer_reaches_java_declarations_like_kotlinc() {
    Hosted {
        fixture: "hosted-assignment-java",
        jar: "assignment-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.assignment",
        option: "annotation=j.Assign",
        program: assignment_program::JAVA_MAIN,
        library: Some(assignment_program::java_library()),
    }
    .matches_kotlinc();
}

/// Records what the frontend asks about assignments.
#[derive(Debug, Default)]
struct AskedAlterations(std::sync::Mutex<Vec<(String, bool)>>);

impl FirQueryPlugin for AskedAlterations {
    fn sources(&self, _module: &ModuleHeaders) -> Result<(), ModuleIrRefusal> {
        Ok(())
    }

    fn function_type_kinds(&self) -> Result<Vec<FunctionTypeKind>, ModuleIrRefusal> {
        Ok(Vec::new())
    }

    fn sam_takes_receiver(&self, _converted: &ClassName) -> Result<bool, ModuleIrRefusal> {
        Ok(false)
    }

    fn alters_assignment(
        &self,
        target: &ClassName,
        writable: bool,
    ) -> Result<bool, ModuleIrRefusal> {
        let class = target.classes.last().expect("a class has a name").clone();
        self.0
            .lock()
            .expect("no thread panics while it records")
            .push((class, writable));
        Ok(false)
    }
}

/// The frontend's diagnostics for `src` over the stdlib and the JDK, with `plugin` answering as the
/// hosted FIR extensions.
fn front_end_diagnostics_with_query_plugin(
    sources: &[&str],
    plugin: std::sync::Arc<dyn krusty_plugin_api::fir::FirQueryPlugin>,
) -> Vec<(usize, usize, String)> {
    front_end_diagnostics_over_library(sources, Vec::new(), plugin)
}

/// [`front_end_diagnostics_with_query_plugin`] with a compiled `library` on the classpath.
fn front_end_diagnostics_over_library(
    sources: &[&str],
    library: Vec<PathBuf>,
    plugin: std::sync::Arc<dyn krusty_plugin_api::fir::FirQueryPlugin>,
) -> Vec<(usize, usize, String)> {
    let mut cp = vec![common::stdlib_jar()];
    cp.extend(library);
    let jdk = common::jdk_modules();
    common::on_compiler_thread(|| {
        let cp = common::fresh_classpath(&cp, Some(jdk.as_path()));
        front_end_diagnostics_on(
            cp,
            sources,
            krusty::plugins::registry::NativePlugins::default().with_query_plugin(plugin),
        )
    })
}

/// The frontend's diagnostics for `sources` over `classpath`, running `plugins`. Call it on the
/// compiler thread.
fn front_end_diagnostics_on(
    classpath: std::sync::Arc<krusty::jvm::classpath::Classpath>,
    sources: &[&str],
    plugins: krusty::plugins::registry::NativePlugins,
) -> Vec<(usize, usize, String)> {
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(classpath)
            .expect("JVM provider initialization"),
    );
    let provider = krusty::frontend::PlatformProvider::new(
        krusty::compilation_target::CompilationTarget::Jvm,
        platform,
    )
    .with_native_plugins(plugins);
    diagnostics_of(provider, sources)
}

/// The frontend's diagnostics for `sources` against the platform `provider` publishes.
fn diagnostics_of(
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

/// kotlinc offers its assignment alterers a `var` as it does a `val`, so krusty asks about every
/// kind of property write; an alterer's change of a `var` is then refused, not passed over.
#[test]
fn the_hosted_alterers_are_offered_every_kind_of_var_assignment() {
    const PROGRAM: &str = "\
class Local
class Member
class Implicit
class TopLevel
class Extension
class Shared
class Fixed

class Holder {
    var member = Member()
    var implicit = Implicit()
    val fixed = Fixed()

    fun write() {
        implicit = Implicit()
    }

    companion object {
        var shared = Shared()
    }
}

var top = TopLevel()

var Holder.extended: Extension
    get() = Extension()
    set(value) {}

fun test(holder: Holder) {
    var local = Local()
    local = Local()
    holder.member = Member()
    holder.extended = Extension()
    Holder.shared = Shared()
    top = TopLevel()
    holder.fixed = Fixed()
}
";
    let asked = std::sync::Arc::new(AskedAlterations::default());
    let plugin: std::sync::Arc<dyn FirQueryPlugin> = asked.clone();
    let diagnostics = front_end_diagnostics_with_query_plugin(&[PROGRAM], plugin)
        .into_iter()
        .map(|(_, _, message)| message)
        .collect::<Vec<_>>();
    assert_eq!(diagnostics, ["'val' cannot be reassigned."]);
    let mut questions = asked
        .0
        .lock()
        .expect("no thread panics while it records")
        .clone();
    questions.sort();
    let expected = [
        ("Extension", true),
        ("Fixed", false),
        ("Implicit", true),
        ("Local", true),
        ("Member", true),
        ("Shared", true),
        ("TopLevel", true),
    ]
    .map(|(class, writable)| (class.to_string(), writable));
    assert_eq!(questions, expected);
}

/// The one function type kind the Compose plugin registers: `@Composable` makes a function type a
/// `ComposableFunction`.
#[derive(Debug)]
struct ComposableKind;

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

const COMPOSABLE: &str = "\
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
fn joined_classpath(library: &[PathBuf]) -> String {
    std::iter::once(common::stdlib_jar())
        .chain(library.iter().cloned())
        .map(|entry| entry.display().to_string())
        .collect::<Vec<_>>()
        .join(":")
}

/// The errors kotlinc with its Compose plugin reports for `program`, each with its line, column
/// and whole message.
fn compose_reference_errors(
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

/// krusty, asking a plugin that registers the Compose kind, reports exactly the errors kotlinc with
/// the Compose plugin reports, and `count` of them.
fn assert_kinds_match_kotlinc(fixture: &str, program: &str, count: usize) {
    let reference = compose_reference_errors(fixture, program, &[]);
    assert_eq!(reference.len(), count, "{reference:#?}");
    let plugin = std::sync::Arc::new(ComposableKind);
    assert_eq!(
        front_end_diagnostics_with_query_plugin(&[COMPOSABLE, program], plugin),
        reference
    );
}

/// A function type written with a registered kind's annotation is a type of that kind, unrelated to
/// other function types: kotlinc with the Compose plugin reports these for `@Composable`.
#[test]
fn a_written_function_type_takes_the_kind_its_annotation_names() {
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable

typealias Block = @Composable () -> Unit

fun parameter(c: @Composable () -> Unit) {
    val plain: () -> Unit = c
}

fun receiver(c: @Composable Int.(String) -> Unit) {
    val plain: Int = c
}

fun aliased(c: Block) {
    val plain: Int = c
}

fun nullable(c: (@Composable () -> Unit)?) {
    val plain: Int = c
}

fun local(c: @Composable () -> Unit) {
    val same: @Composable () -> Unit = c
    val function: Function<Unit> = same
    val any: Any = same
}

class Holder(val held: @Composable () -> Unit) {
    fun read(): Int = held
}
";
    assert_kinds_match_kotlinc("written", PROGRAM, 5);
}

/// The kind is part of the type: it keeps two overloads apart, and it survives the approximation of
/// a captured type argument.
#[test]
fn a_rebuilt_function_type_keeps_its_kind() {
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable

fun over(block: () -> Unit) {}
fun over(block: @Composable () -> Unit) {}

class Holder<T> {
    fun get(): @Composable () -> T = TODO()
}

fun captured(holder: Holder<*>) {
    val plain: Int = holder.get()
    val block = holder.get()
    val approximated: Int = block
}
";
    assert_kinds_match_kotlinc("rebuilt", PROGRAM, 2);
}

/// The kind is part of an override's signature, and a diagnostic names it.
#[test]
fn an_override_keeps_the_kind_of_a_function_type() {
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable

interface Taker {
    fun take(block: @Composable () -> Unit)
}

abstract class Wrong : Taker {
    override fun take(block: () -> Unit) {}
}
";
    assert_kinds_match_kotlinc("override", PROGRAM, 1);
}

/// A lambda takes the kind of the function type it is expected to have, or the one its own
/// annotation names.
#[test]
fn a_lambda_takes_a_function_type_kind() {
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable

fun take(block: @Composable () -> Unit) {}
fun ret(): @Composable () -> Unit = {}

fun test(flag: Boolean) {
    take {}
    take({})
    val a: @Composable () -> Unit = {}
    val b: @Composable (Int) -> String = { it.toString() }
    val c: @Composable () -> Unit = if (flag) ({}) else ({})
    val i: Int = a
    var v: @Composable () -> Unit = a
    v = {}
    val d: Int = @Composable {}
}
";
    assert_kinds_match_kotlinc("lambda", PROGRAM, 2);
}

/// One function type is of one kind: a `suspend` type written with a registered kind's annotation
/// asks for two, which kotlinc reports at the start of the written type.
#[test]
fn a_suspend_function_type_cannot_also_take_a_plugin_kind() {
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable

typealias Both = suspend @Composable () -> Unit

fun parameter(s: @Composable suspend () -> Unit) {}

fun nullable(s: (@Composable suspend () -> Unit)?) {}

fun local() {
    val s: (@Composable suspend () -> Unit)? = null
}
";
    assert_kinds_match_kotlinc("suspend-conflict", PROGRAM, 4);
}

/// A function type a library declares with a kind's annotation is of that kind wherever it is
/// read: a parameter, a result and a property, of a top-level declaration or a class member.
#[test]
fn a_library_function_type_takes_the_kind_its_annotation_names() {
    const LIBRARY: &str = "\
package widgets

import androidx.compose.runtime.Composable

fun frame(content: @Composable () -> Unit) {}

fun content(): @Composable () -> Unit = {}

val stored: @Composable () -> Unit = {}

class Panel(val header: @Composable () -> Unit) {
    fun body(content: @Composable () -> Unit) {}

    fun footer(): @Composable () -> Unit = {}
}
";
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable
import widgets.Panel
import widgets.content
import widgets.frame
import widgets.stored

fun result() {
    val kept: @Composable () -> Unit = content()
    val plain: () -> Unit = content()
}

fun property() {
    val kept: @Composable () -> Unit = stored
    val plain: () -> Unit = stored
}

fun parameter(composable: @Composable () -> Unit, plain: () -> Unit) {
    frame(composable)
    frame {}
    frame(plain)
}

fun members(panel: Panel, composable: @Composable () -> Unit, plain: () -> Unit) {
    Panel(composable).body(composable)
    val header: () -> Unit = panel.header
    val footer: () -> Unit = panel.footer()
    panel.body(plain)
    Panel(plain)
}
";
    let mut classpath =
        krusty::toolchain::compose_runtime_jars().expect("the Compose runtime is provisioned");
    let mut arguments = plugin_switches(
        "compose-compiler-plugin.jar",
        "androidx.compose.compiler.plugins.kotlin",
        &[],
    );
    arguments.extend(["-cp".to_string(), joined_classpath(&classpath)]);
    let library = common::kotlinc_lib::kotlinc_lib_out_with(&[("Widgets.kt", LIBRARY)], &arguments)
        .expect("the reference compiler builds the library");
    classpath.push(library);
    let reference = compose_reference_errors("library", PROGRAM, &classpath);
    assert_eq!(reference.len(), 7, "{reference:#?}");
    let plugin = std::sync::Arc::new(ComposableKind);
    assert_eq!(
        front_end_diagnostics_over_library(&[PROGRAM], classpath, plugin),
        reference
    );
}

/// A function value passed as an argument keeps its kind: it does not fit a parameter of another.
#[test]
fn a_function_value_argument_of_another_kind_is_rejected() {
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable

fun composable(content: @Composable () -> Unit) {}

fun plain(content: () -> Unit) {}

fun pass(kinded: @Composable () -> Unit, regular: () -> Unit) {
    composable(kinded)
    composable(regular)
    plain(regular)
    plain(kinded)
}
";
    assert_kinds_match_kotlinc("argument", PROGRAM, 2);
}

/// A member or constructor argument of another kind is the same mismatch a top-level one is.
#[test]
fn a_member_argument_of_another_kind_is_rejected() {
    const PROGRAM: &str = "\
package p

import androidx.compose.runtime.Composable

class Panel(val header: @Composable () -> Unit) {
    fun body(content: @Composable () -> Unit) {}

    fun plain(content: () -> Unit) {}
}

fun members(panel: Panel, kinded: @Composable () -> Unit, regular: () -> Unit) {
    Panel(kinded).body(kinded)
    panel.plain(regular)
    panel.body(regular)
    panel.plain(kinded)
    Panel(regular)
}
";
    assert_kinds_match_kotlinc("member-argument", PROGRAM, 3);
}

/// Compilations share a classpath's records, so one compilation's kinds must not reach another
/// that runs without the plugin.
#[test]
fn a_shared_classpath_keeps_no_compilation_s_function_type_kinds() {
    const LIBRARY: &str = "\
package widgets

import androidx.compose.runtime.Composable

class Panel(val header: @Composable () -> Unit) {
    fun footer(): @Composable () -> Unit = {}
}

fun frame(): @Composable () -> Unit = {}
";
    const PROGRAM: &str = "\
package p

import widgets.Panel
import widgets.frame

fun read(panel: Panel) {
    val header: () -> Unit = panel.header
    val footer: () -> Unit = panel.footer()
    val top: () -> Unit = frame()
}
";
    let mut classpath =
        krusty::toolchain::compose_runtime_jars().expect("the Compose runtime is provisioned");
    let mut arguments = plugin_switches(
        "compose-compiler-plugin.jar",
        "androidx.compose.compiler.plugins.kotlin",
        &[],
    );
    arguments.extend(["-cp".to_string(), joined_classpath(&classpath)]);
    let library = common::kotlinc_lib::kotlinc_lib_out_with(&[("Widgets.kt", LIBRARY)], &arguments)
        .expect("the reference compiler builds the library");
    classpath.push(library);
    classpath.push(common::stdlib_jar());
    let jdk = common::jdk_modules();
    common::on_compiler_thread(|| {
        let shared = common::fresh_classpath(&classpath, Some(jdk.as_path()));
        let with_plugin = krusty::plugins::registry::NativePlugins::default()
            .with_query_plugin(std::sync::Arc::new(ComposableKind));
        let kinded = front_end_diagnostics_on(shared.clone(), &[PROGRAM], with_plugin);
        assert_eq!(kinded.len(), 3, "{kinded:#?}");
        let plain = front_end_diagnostics_on(shared, &[PROGRAM], Default::default());
        assert_eq!(plain, Vec::new());
    });
}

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
    let plugin = std::sync::Arc::new(ComposableKind);
    assert_eq!(
        front_end_diagnostics_over_library(&[PROGRAM], jars, plugin),
        reference
    );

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
