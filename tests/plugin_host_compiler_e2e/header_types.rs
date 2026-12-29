//! What a hosted status transformer reads from a declaration's header, against what the same
//! transformer reads in kotlinc.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::process::Command;

use super::support;

/// Reports the header of every declaration whose name starts with `probe` or `Probe`.
const DESCRIBING_PLUGIN: &str = r#"@file:OptIn(
    org.jetbrains.kotlin.compiler.plugin.ExperimentalCompilerApi::class,
    org.jetbrains.kotlin.fir.symbols.SymbolInternals::class,
)
package fixture

import org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar
import org.jetbrains.kotlin.config.CompilerConfiguration
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.declarations.FirCallableDeclaration
import org.jetbrains.kotlin.fir.declarations.FirConstructor
import org.jetbrains.kotlin.fir.declarations.FirDeclaration
import org.jetbrains.kotlin.fir.declarations.FirDeclarationStatus
import org.jetbrains.kotlin.fir.declarations.FirFunction
import org.jetbrains.kotlin.fir.declarations.FirRegularClass
import org.jetbrains.kotlin.fir.declarations.FirTypeParameter
import org.jetbrains.kotlin.fir.declarations.FirTypeParameterRef
import org.jetbrains.kotlin.fir.declarations.FirValueParameter
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter
import org.jetbrains.kotlin.fir.extensions.FirStatusTransformerExtension
import org.jetbrains.kotlin.fir.types.FirResolvedTypeRef
import org.jetbrains.kotlin.fir.types.FirTypeRef
import org.jetbrains.kotlin.fir.types.classId
import org.jetbrains.kotlin.fir.types.coneType

private fun show(type: FirTypeRef): String =
    if (type is FirResolvedTypeRef) "${type.coneType}" else "implicit"

private fun show(parameter: FirTypeParameterRef): String {
    val declared = parameter.symbol.fir
    // A captured type parameter is another declaration's, which says its own variance and bounds.
    if (parameter !is FirTypeParameter) return "captured ${declared.name}"
    return "${declared.variance.label} ${"reified".takeIf { declared.isReified }.orEmpty()}" +
        "${declared.name} : ${declared.bounds.joinToString { show(it) }}"
}

private fun show(parameter: FirValueParameter): String = listOfNotNull(
    "vararg".takeIf { parameter.isVararg },
    "${parameter.name}: ${show(parameter.returnTypeRef)}",
    "=".takeIf { parameter.defaultValue != null },
    parameter.annotations.joinToString { "@${it.annotationTypeRef.coneType.classId}" }.takeIf { it.isNotEmpty() },
).joinToString(" ")

/** The modifiers a header says a declaration has. */
private fun modifiers(status: FirDeclarationStatus): String = listOfNotNull(
    "companion".takeIf { status.isCompanion },
    "inner".takeIf { status.isInner },
    "data".takeIf { status.isData },
    "value".takeIf { status.isValue },
    "fun-interface".takeIf { status.isFun },
    "operator".takeIf { status.isOperator },
    "infix".takeIf { status.isInfix },
    "inline".takeIf { status.isInline },
    "suspend".takeIf { status.isSuspend },
    "const".takeIf { status.isConst },
    "lateinit".takeIf { status.isLateInit },
).joinToString(" ")

private fun describe(declaration: FirDeclaration): String? = when (declaration) {
    is FirRegularClass -> "class ${declaration.name} <${declaration.typeParameters.joinToString { show(it) }}> : " +
        declaration.superTypeRefs.map { show(it) }.filter { it != "kotlin/Any" }.joinToString()
    is FirConstructor -> "constructor of ${show(declaration.returnTypeRef)}(" +
        declaration.valueParameters.joinToString { show(it) } + ")"
    is FirCallableDeclaration -> listOf(
        "context(${declaration.contextParameters.joinToString { show(it) }})",
        "<${declaration.typeParameters.joinToString { show(it) }}>",
        "${declaration.receiverParameter?.typeRef?.let(::show)}.${declaration.symbol.name}",
        (declaration as? FirFunction)?.valueParameters?.joinToString(prefix = "(", postfix = ")") { show(it) }.orEmpty(),
        ": ${show(declaration.returnTypeRef)}",
    ).joinToString(" ")
    else -> null
}

/** Whether the source declared it under a name starting with `probe` or `Probe`. */
private fun probes(declaration: FirDeclaration): Boolean {
    val name = when (declaration) {
        is FirRegularClass -> declaration.name.asString()
        is FirConstructor -> declaration.returnTypeRef.coneType.classId?.shortClassName?.asString()
        is FirCallableDeclaration -> declaration.symbol.name.asString()
        else -> null
    }
    return name != null && (name.startsWith("probe") || name.startsWith("Probe"))
}

class Describing(session: FirSession) : FirStatusTransformerExtension(session) {
    override fun needTransformStatus(declaration: FirDeclaration): Boolean = true

    override fun transformStatus(status: FirDeclarationStatus, declaration: FirDeclaration): FirDeclarationStatus {
        describe(declaration)
            ?.takeIf { probes(declaration) }
            ?.let { java.io.File("REPORT").appendText("[${modifiers(status)}] $it\n") }
        return status
    }
}

class DescribingExtensions : FirExtensionRegistrar() {
    override fun ExtensionRegistrarContext.configurePlugin() {
        +::Describing
    }
}

class DescribingRegistrar : CompilerPluginRegistrar() {
    override val pluginId = "fixture.describing"
    override val supportsK2 = true
    override fun ExtensionStorage.registerExtensions(configuration: CompilerConfiguration) {
        FirExtensionRegistrarAdapter.registerExtension(DescribingExtensions())
    }
}
"#;

const DESCRIBED_SOURCE: &str = r#"package demo

annotation class Mark

interface Base<T>

class ProbeHolder<out T : CharSequence, K>(val probeStored: List<T>) : Base<K> {
    constructor(probeSecond: K, vararg probeRest: String) : this(emptyList())

    fun probeMember(@Mark probeValue: Int = 0): T? = null

    inner class ProbeInner<I> : Base<I> {
        fun probeBoth(): Pair<T, I>? = null
    }

    val probeInferred = 1
    val probeGetter: Map<K, *>? get() = null
    var probeVariable: Array<in K>? = null
}

enum class ProbeEnum {
    ONE {
        fun probeEntry(probeCount: Int, vararg probeNames: String): List<String> = probeNames.toList()
        val probeEntryValue: Int? get() = null
        fun String.probeEntryExtension() = Unit
    }
}

object ProbeObject : Base<String>

data class ProbeData(val probeField: Int) {
    companion object ProbeCompanion {
        const val probeConstant = 1
    }
    operator fun plus(other: ProbeData): ProbeData = other
    infix fun probeInfix(other: Int): Int = other
}

@JvmInline
value class ProbeValue(val probeWrapped: Int)

fun interface ProbeAction {
    fun probeRun()
}

class ProbeLate {
    lateinit var probeLateinit: String
}

inline fun <reified R : Comparable<R>> probeGeneric(vararg probeValues: Int, noinline probeBlock: R.(Int) -> Unit = {}) {}

suspend fun probeSuspending(probeBlock: suspend (String) -> Int): Int = 0

context(probeScope: String)
fun <A> List<A>?.probeExtension(probeOther: A & Any, probeArray: Array<out A>) = Unit

val <E> List<E>.probeFirst: E? get() = null

fun probeImplicit() = 1

fun probeBlockBody() {}

fun <F : Any> probeLocal(seed: F) {
    class ProbeLocalClass : Base<F> {
        fun probeCaptured(probeGiven: F): List<F> = listOf(probeGiven)
    }
    val anonymous = object : Base<F> {
        fun probeAnonymous(): F? = null
    }
}

fun box(): String = "OK"
"#;

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_hosted_status_transformer_reads_the_headers_kotlinc_shows_it() {
    let (runtime, _env) = support::runtime();
    let version = support::kotlin_version();
    let root = std::env::temp_dir().join(format!("krusty-cli-header-types-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let plugin_src = root.join("Describing.kt");
    let plugin_classes = root.join("plugin-classes");
    let plugin_jar = root.join("describing.jar");
    let user_src = root.join("Main.kt");
    let report = root.join("report.txt");
    let kotlinc_out = root.join("kotlinc");
    let krusty_out = root.join("krusty");
    for dir in [&plugin_classes, &kotlinc_out, &krusty_out] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(
        &plugin_src,
        DESCRIBING_PLUGIN.replace("REPORT", &report.display().to_string()),
    )
    .unwrap();
    support::kotlinc(
        &runtime,
        &runtime.compiler_classpath,
        &plugin_classes,
        &[&plugin_src],
        &[],
    );
    let services = plugin_classes.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    std::fs::write(
        services.join("org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar"),
        "fixture.DescribingRegistrar\n",
    )
    .unwrap();
    super::cli::write_jar_from_dir(&plugin_classes, &plugin_jar);
    std::fs::write(&user_src, DESCRIBED_SOURCE).unwrap();
    let plugin_flag = format!("-Xplugin={}", plugin_jar.display());
    let stdlib = super::cli::stdlib_jar(&runtime);
    // What the transformer saw, whatever order and however often each compiler asked.
    let seen = || -> BTreeSet<String> {
        let text = std::fs::read_to_string(&report).expect("the transformer's report");
        std::fs::remove_file(&report).unwrap();
        text.lines().map(str::to_string).collect()
    };

    support::kotlinc(
        &runtime,
        std::slice::from_ref(&stdlib),
        &kotlinc_out,
        &[&user_src],
        &[OsStr::new(&plugin_flag)],
    );
    let kotlinc = seen();
    let output = Command::new(crate::common::krusty_binary())
        .args([
            &plugin_flag,
            &format!("-Xkotlin-reference-version={version}"),
            "-cp",
            &stdlib.display().to_string(),
            "-d",
            &krusty_out.display().to_string(),
            &user_src.display().to_string(),
        ])
        .output()
        .expect("run krusty CLI with a status plugin");
    assert!(
        output.status.success(),
        "krusty failed ({:?}):\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(seen(), kotlinc);
}
