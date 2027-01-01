//! The dependency facts frozen at the backend boundary answer every identity the file's IR holds,
//! and each answer is what the provider normalized for that exact declaration.

use krusty::compilation_target::CompilationTarget;
use std::sync::Arc;
use std::sync::Mutex;

use krusty::backend::{
    referenced_dependencies, Artifact, Backend, BackendCallableFact, BackendPropertyFact,
    CheckedBackendCallables, CheckedIrFile, DependencyFactError,
};
use krusty::compiler::emit_analyzed;
use krusty::diag::DiagSink;
use krusty::features::Session;
use krusty::fir::{ExternalCallableId, ExternalPropertyId};
use krusty::jvm::classpath::Classpath;
use krusty::libraries::ExternalCallableKind;
use krusty::source::SourceInput;
use krusty::types::{type_name, Ty};

/// Two repository-owned dependencies publish the same top-level and member spellings. Distinct
/// identities, rather than a stdlib special case, must keep their frozen realizations apart.
/// `lib` also declares properties and a `listOf` that shares the stdlib's name.
const LIBRARY: &str = r#"package lib

val version: Int = 1

fun collide(value: String): String = value

fun listOf(vararg elements: String): List<String> = elements.asList()

class Text {
    val length: Long = 3L
}

class Buffer {
    var count: Int = 0
    val label: String get() = "buffer"
    fun append(value: String): String = value
}

@JvmInline
value class Meters(val value: Int)

open class Base(val seed: Int) {
    var mutableSeed: Int = seed
    open fun greet(name: String = "x"): String = name
    open val tag: String get() = "base"
}
"#;

const OTHER_LIBRARY: &str = r#"package other

fun collide(value: String): String = value

class Buffer {
    fun append(value: String): String = value
}
"#;

const PROGRAM: &str = r#"import lib.Buffer as LibBuffer
import lib.collide as libCollide
import other.Buffer as OtherBuffer
import other.collide as otherCollide

fun box(): String {
    val left = LibBuffer().append(libCollide("O"))
    val right = OtherBuffer().append(otherCollide("K"))
    return left + right
}
"#;

/// References `lib`'s properties and the stdlib names those declarations share.
const PROPERTY_PROGRAM: &str = r#"import lib.Buffer
import lib.Text
import lib.listOf as libListOf
import lib.version

fun box(): String {
    val names = listOf("b", "a")
    val mine = libListOf("c")
    val builder = StringBuilder()
    builder.append(names.size)
    val buffer = Buffer()
    buffer.append("x")
    buffer.count = version
    val label = Buffer::label
    val read = names.first() == "b" && mine.size == 1 && label(buffer) == "buffer"
    val text: CharSequence = builder
    val lengths = Text().length == 3L && text.length == 1
    return if (read && lengths && buffer.count == 1) "OK" else "fail"
}
"#;

/// Exercises every side-table source of a dependency identity: a primary and a secondary super
/// constructor, override edges of a function and a property, a module call that takes its omitted
/// arguments' defaults from a dependency declaration, and a delegate convention.
const SOURCES: &str = r#"import lib.Base
import lib.Buffer
import lib.Meters

class Direct : Base(2)

class Child : Base {
    constructor() : super(1)
    override fun greet(name: String): String = super.greet(name) + seed
    override val tag: String get() = "child"
}

fun greetings(): String = Child().greet()

val lazyValue: Int by lazy { 3 }

fun properties(): Int {
    val tag = Direct().tag
    val reference = Base::tag
    val storage = Meters::value
    val buffer = Buffer()
    buffer.count = 2
    return tag.length + reference(Child()).length + storage(Meters(4)) + buffer.count
}
"#;

/// Every callable fact of the file, with its identity, in identity order.
type Recorded = Vec<(ExternalCallableId, BackendCallableFact)>;

struct SingleCallableProvider {
    identity: ExternalCallableId,
    realization: krusty::libraries::ExternalCallableRealization,
}

impl krusty::symbol_source::SymbolSource for SingleCallableProvider {
    fn external_callable(
        &self,
        identity: ExternalCallableId,
    ) -> Option<krusty::libraries::ExternalCallableRealization> {
        (identity == self.identity).then(|| self.realization.clone())
    }
}

/// Each non-ordinary-call source of a dependency identity, read straight off the checked IR the
/// backend receives, and the identities it carries.
fn dependency_identity_carriers(
    ir: &krusty::ir::IrFile,
) -> Vec<(&'static str, ExternalCallableId)> {
    use krusty::fir::{
        FirCallTarget, ResolvedFunctionOverrideTarget, ResolvedPropertyOverrideTarget,
    };
    let mut carriers = Vec::new();
    for target in ir.external_super_constructors.values() {
        carriers.push(("super constructor", target.declaration));
    }
    for target in ir.external_secondary_super_constructors.values() {
        carriers.push(("secondary super constructor", target.declaration));
    }
    for edge in ir.function_overrides.values().flatten() {
        for target in [edge.implementation, edge.overridden] {
            if let ResolvedFunctionOverrideTarget::External(callable) = target {
                carriers.push(("function override", callable));
            }
        }
    }
    for edge in ir.property_overrides.values().flatten() {
        for target in edge
            .implementation
            .checked()
            .into_iter()
            .chain([edge.overridden])
        {
            if let ResolvedPropertyOverrideTarget::External(accessor) = target {
                carriers.push(("property override", accessor));
            }
        }
    }
    for expression in &ir.exprs {
        if let krusty::ir::IrExpr::Call { callee, .. } = expression {
            match &**callee {
                krusty::ir::Callee::ModuleWithDefaults {
                    default_provider: ResolvedFunctionOverrideTarget::External(provider),
                    ..
                } => carriers.push(("default provider", *provider)),
                krusty::ir::Callee::Super {
                    declaration: Some(ResolvedFunctionOverrideTarget::External(declaration)),
                    ..
                } => carriers.push(("super call", *declaration)),
                _ => {}
            }
        }
    }
    for plan in ir
        .checked_properties
        .values()
        .filter_map(|property| property.delegate_plan.as_ref())
    {
        for call in plan
            .provide_delegate
            .iter()
            .chain([&plan.get_value])
            .chain(&plan.set_value)
        {
            if let FirCallTarget::External { declaration, .. } = call.target {
                carriers.push(("delegate convention", declaration));
            }
        }
    }
    carriers
}

/// Each carrier of a dependency property identity, read straight off the checked IR the backend
/// receives: reads, writes and property references.
fn property_carriers(ir: &krusty::ir::IrFile) -> Vec<(&'static str, ExternalPropertyId)> {
    use krusty::fir::{FirPropertyReferenceTarget, FirPropertyTarget};
    use krusty::ir::{IrCheckedOperation, IrExpr};
    let mut carriers = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Checked(operation) = expression else {
            continue;
        };
        match &**operation {
            IrCheckedOperation::ExternalPropertyRead { target, .. } => {
                carriers.push(("property read", *target))
            }
            IrCheckedOperation::ExternalPropertyWrite { target, .. } => {
                carriers.push(("property write", *target))
            }
            IrCheckedOperation::PropertyReference {
                target: FirPropertyReferenceTarget::External { getter, setter, .. },
                ..
            } => {
                for accessor in std::iter::once(getter).chain(setter) {
                    if let FirPropertyTarget::External { property, .. } = accessor.as_ref() {
                        carriers.push(("property reference", *property));
                    }
                }
            }
            _ => {}
        }
    }
    carriers
}

/// Records the frozen facts of every file after checking them against the provider's own records.
struct FactRecorder {
    classpath: Arc<Classpath>,
    callables: Mutex<Recorded>,
    carriers: Mutex<Vec<(&'static str, ExternalCallableId)>>,
    properties: Mutex<Vec<(ExternalPropertyId, BackendPropertyFact)>>,
    property_carriers: Mutex<Vec<(&'static str, ExternalPropertyId)>>,
}

impl Backend for FactRecorder {
    type State = ();

    fn compilation_target(&self) -> krusty::compilation_target::CompilationTarget {
        CompilationTarget::Jvm
    }

    fn lower_ir_file(
        &self,
        file: CheckedIrFile<'_>,
        _state: &mut Self::State,
        _diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        let referenced = referenced_dependencies(&file.ir);
        let mut held = referenced.callables.clone();
        for property in referenced.properties {
            let fact = file
                .callables
                .property(property)
                .expect("every referenced property has a frozen fact");
            let realization = self
                .classpath
                .external_property(property)
                .expect("the provider answers for its own property identity");
            let getter = self
                .classpath
                .external_callable(realization.getter)
                .expect("the provider answers for its own getter identity");
            assert_eq!(
                *fact,
                BackendPropertyFact {
                    name: realization.name.into_boxed_str(),
                    getter: realization.getter,
                    setter: realization.setter,
                    owner: getter.callable.owner,
                    result: getter.callable.ret,
                    declares_value_class_storage: realization.declares_value_class_storage,
                    compile_time_constant: realization
                        .compile_time_constant
                        .as_ref()
                        .and_then(krusty::ir::IrConst::from_library_constant),
                }
            );
            for accessor in std::iter::once(fact.getter).chain(fact.setter) {
                assert!(file.callables.callable(accessor).is_some());
                held.insert(accessor);
            }
            self.properties
                .lock()
                .unwrap()
                .push((property, fact.clone()));
        }
        self.carriers
            .lock()
            .unwrap()
            .extend(dependency_identity_carriers(&file.ir));
        self.property_carriers
            .lock()
            .unwrap()
            .extend(property_carriers(&file.ir));
        for callable in &held {
            let fact = file
                .callables
                .callable(*callable)
                .expect("every referenced callable has a frozen fact");
            let realization = self
                .classpath
                .external_callable(*callable)
                .expect("the provider answers for its own callable identity");
            let declaration = realization.callable;
            assert_eq!(fact.name, declaration.name);
            assert_eq!(
                fact.physical_name.as_deref(),
                declaration.physical_name.as_deref()
            );
            assert_eq!(
                fact.reflection_name.as_deref(),
                declaration.reflection_name.as_deref()
            );
            assert_eq!(fact.physical_owner, declaration.owner);
            assert_eq!(fact.kind, realization.kind);
            assert_eq!(fact.owner_is_interface, declaration.owner_is_interface);
            assert_eq!(fact.compiler_intrinsic, declaration.compiler_intrinsic);
            assert_eq!(fact.semantic_role, declaration.semantic_role);
            assert_eq!(fact.member_realization, declaration.member_realization);
            assert_eq!(fact.params, declaration.params);
            assert_eq!(fact.physical_params, declaration.physical_params);
            assert_eq!(fact.physical_ret, declaration.physical_ret);
            assert_eq!(fact.descriptor, declaration.descriptor);
            assert_eq!(fact.inline, declaration.inline);
            assert_eq!(fact.source_receiver, declaration.source_receiver);
            assert_eq!(fact.context_count, declaration.context_count);
            assert_eq!(fact.declared_params, declaration.declared_params);
            assert_eq!(fact.inline_modifiers, declaration.inline_modifiers);
            assert_eq!(
                fact.nonvirtual_realization,
                declaration.nonvirtual_realization
            );
            assert_eq!(
                fact.generic_sig.as_deref(),
                declaration.generic_sig.as_deref()
            );
            assert_default_realization(
                fact.default_realization.as_deref(),
                declaration.default_realization.as_deref(),
            );
            self.callables
                .lock()
                .unwrap()
                .push((*callable, fact.clone()));
        }
        let mut unreferenced = 0;
        for raw in 0.. {
            let identity = ExternalCallableId::from_raw(raw);
            if self.classpath.external_callable(identity).is_none() {
                break;
            }
            if !held.contains(&identity) {
                assert!(file.callables.callable(identity).is_none());
                unreferenced += 1;
            }
        }
        assert!(
            unreferenced > 0,
            "the provider knows declarations this file never selected"
        );
        Vec::new()
    }

    fn finalize(&self, _state: Self::State, _module_name: &str) -> Vec<Artifact> {
        Vec::new()
    }
}

fn platform_paths() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    paths.extend(krusty::jvm::kotlin_stdlib_jar());
    paths.extend(krusty::jvm::classpath::platform_jdk_modules(None));
    paths
}

fn analyze(
    source: &str,
    stem: &str,
    classpath: &Arc<Classpath>,
    diagnostics: &mut DiagSink,
) -> krusty::frontend::SourceSetAnalysis {
    let inputs = [SourceInput::kotlin(source).with_file_stem(stem)];
    let stems = [stem.to_string()];
    krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        krusty::frontend::PlatformProvider::jvm(Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        )),
        &Session::default(),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        diagnostics,
    )
}

fn analyze_many(
    sources: &[(&str, &str)],
    classpath: &Arc<Classpath>,
    diagnostics: &mut DiagSink,
) -> (krusty::frontend::SourceSetAnalysis, Vec<String>) {
    let inputs = sources
        .iter()
        .map(|(source, stem)| SourceInput::kotlin(source).with_file_stem(stem))
        .collect::<Vec<_>>();
    let stems = sources
        .iter()
        .map(|(_, stem)| (*stem).to_string())
        .collect::<Vec<_>>();
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        krusty::frontend::PlatformProvider::jvm(Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        )),
        &Session::new(krusty::features::LangFeatures::new(), "lib"),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        diagnostics,
    );
    (analysis, stems)
}

/// Compile the repository-owned library with krusty and return the directory holding its classes.
fn compile_library() -> std::path::PathBuf {
    let classpath = Arc::new(Classpath::new(platform_paths()));
    let mut diagnostics = DiagSink::new();
    let (analysis, stems) = analyze_many(
        &[(LIBRARY, "Lib"), (OTHER_LIBRARY, "Other")],
        &classpath,
        &mut diagnostics,
    );
    let artifacts = emit_analyzed(
        analysis,
        &stems,
        &crate::JvmBackend::new(classpath),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let directory = std::env::temp_dir().join(format!(
        "krusty-dependency-facts-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    for (path, bytes) in artifacts {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().expect("an artifact has a directory"))
            .expect("create the library class directory");
        std::fs::write(path, bytes).expect("write a library class");
    }
    directory
}

/// Freeze the program's dependency facts over the stdlib, the JDK and the compiled library.
fn frozen_program_facts() -> (Recorded, Vec<(ExternalPropertyId, BackendPropertyFact)>) {
    let (callables, properties, _, _) = frozen_facts(PROGRAM);
    (callables, properties)
}

/// The facts frozen for one program: its callables, its properties, and every side-table carrier
/// the backend saw.
type Frozen = (
    Recorded,
    Vec<(ExternalPropertyId, BackendPropertyFact)>,
    Vec<(&'static str, ExternalCallableId)>,
    Vec<(&'static str, ExternalPropertyId)>,
);

/// Freeze `program`'s dependency facts over the stdlib, the JDK and the compiled library.
fn frozen_facts(program: &str) -> Frozen {
    let library = compile_library();
    let mut paths = platform_paths();
    paths.push(library.clone());
    let classpath = Arc::new(Classpath::new(paths));
    let mut diagnostics = DiagSink::new();
    let analysis = analyze(program, "Program", &classpath, &mut diagnostics);
    let recorder = FactRecorder {
        classpath,
        callables: Mutex::default(),
        carriers: Mutex::default(),
        properties: Mutex::default(),
        property_carriers: Mutex::default(),
    };
    let outputs = emit_analyzed(
        analysis,
        &["Program".to_string()],
        &recorder,
        &mut diagnostics,
    );
    std::fs::remove_dir_all(library).expect("remove the library class directory");
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    assert!(outputs.is_empty());
    (
        recorder.callables.into_inner().unwrap(),
        recorder.properties.into_inner().unwrap(),
        recorder.carriers.into_inner().unwrap(),
        recorder.property_carriers.into_inner().unwrap(),
    )
}

/// Assert that the facts published under `name` are exactly `expected`, in any identity order.
fn assert_default_realization(
    actual: Option<&krusty::libraries::DefaultCallRealization>,
    expected: Option<&krusty::libraries::DefaultCallRealization>,
) {
    let (Some(actual), Some(expected)) = (actual, expected) else {
        assert_eq!(actual.is_some(), expected.is_some());
        return;
    };
    assert_eq!(actual.owner, expected.owner);
    assert_eq!(actual.name, expected.name);
    assert_eq!(actual.descriptor, expected.descriptor);
    assert_eq!(actual.declaration_owner, expected.declaration_owner);
    assert_eq!(actual.real_params, expected.real_params);
    assert_eq!(actual.mask_count, expected.mask_count);
    assert_eq!(actual.ret, expected.ret);
    assert_eq!(actual.suspend, expected.suspend);
}

fn fact_name(fact: &BackendCallableFact) -> &str {
    &fact.name
}

fn assert_named(
    facts: &Recorded,
    name: &str,
    expected: &[(krusty::types::TypeName, ExternalCallableKind)],
) {
    let named = facts
        .iter()
        .map(|(_, fact)| fact)
        .filter(|fact| fact_name(fact) == name)
        .map(|fact| (fact.physical_owner, fact.kind))
        .collect::<Vec<_>>();
    assert_eq!(named.len(), expected.len(), "facts named {name}: {named:?}");
    for fact in expected {
        assert!(named.contains(fact), "{fact:?} is not among {named:?}");
    }
}

#[test]
fn frozen_facts_answer_every_dependency_identity_the_ir_references() {
    let (callables, properties) = frozen_program_facts();
    let mut summary = callables
        .iter()
        .map(|(_, fact)| (Some(fact_name(fact)), fact.kind))
        .collect::<Vec<_>>();
    summary.sort_by_key(|(name, kind)| (*name, format!("{kind:?}")));
    assert_eq!(
        summary,
        [
            // `lib.Buffer()` and `other.Buffer()`.
            (Some("<init>"), ExternalCallableKind::Constructor),
            (Some("<init>"), ExternalCallableKind::Constructor),
            // The two repository-owned `Buffer.append` declarations.
            (Some("append"), ExternalCallableKind::Member),
            (Some("append"), ExternalCallableKind::Member),
            // The two repository-owned top-level declarations.
            (Some("collide"), ExternalCallableKind::TopLevel),
            (Some("collide"), ExternalCallableKind::TopLevel),
        ]
    );
    let mut properties = properties
        .iter()
        .map(|(_, fact)| {
            (
                fact.name.as_ref(),
                fact.setter.is_some(),
                fact.owner,
                fact.result,
            )
        })
        .collect::<Vec<_>>();
    properties.sort_by_key(|(name, ..)| *name);
    assert!(
        properties.is_empty(),
        "the same-name program references no dependency property: {properties:?}"
    );
}

#[test]
fn frozen_property_facts_answer_every_referenced_dependency_property() {
    let (_, properties, _, _) = frozen_facts(PROPERTY_PROGRAM);
    let properties = properties
        .iter()
        .map(|(_, fact)| {
            (
                fact.name.as_ref(),
                fact.setter.is_some(),
                fact.owner,
                fact.result,
            )
        })
        .collect::<Vec<_>>();
    let expected = [
        ("count", true, type_name("lib/Buffer"), Ty::Int),
        // Read through `Buffer::label`.
        ("label", false, type_name("lib/Buffer"), Ty::String),
        // `CharSequence.length`, and a repository-owned property with the same name: each fact
        // carries its own getter's declared result.
        (
            "length",
            false,
            type_name("java/lang/CharSequence"),
            Ty::Int,
        ),
        ("length", false, type_name("lib/Text"), Ty::Long),
        // `List.size`, whose getter the JVM provider publishes on the mapped JVM interface.
        ("size", false, type_name("java/util/List"), Ty::Int),
        ("version", false, type_name("lib/LibKt"), Ty::Int),
    ];
    // Identity order is the provider's interning order, so compare as a set of exact facts.
    assert_eq!(properties.len(), expected.len(), "{properties:?}");
    for fact in &expected {
        assert!(
            properties.contains(fact),
            "{fact:?} is not among {properties:?}"
        );
    }
}

#[test]
fn same_named_repository_top_level_functions_have_distinct_facts() {
    let (callables, _) = frozen_program_facts();
    assert_named(
        &callables,
        "collide",
        &[
            (type_name("lib/LibKt"), ExternalCallableKind::TopLevel),
            (type_name("other/OtherKt"), ExternalCallableKind::TopLevel),
        ],
    );
}

#[test]
fn same_named_repository_members_have_distinct_facts() {
    let (callables, _) = frozen_program_facts();
    assert_named(
        &callables,
        "append",
        &[
            (type_name("lib/Buffer"), ExternalCallableKind::Member),
            (type_name("other/Buffer"), ExternalCallableKind::Member),
        ],
    );
}

#[test]
fn every_nonordinary_carrier_of_a_dependency_callable_is_frozen() {
    let (callables, _, carriers, _) = frozen_facts(SOURCES);
    let frozen = callables
        .iter()
        .map(|(identity, _)| *identity)
        .collect::<std::collections::HashSet<_>>();
    let mut sources = carriers
        .iter()
        .map(|(source, _)| *source)
        .collect::<Vec<_>>();
    sources.sort_unstable();
    sources.dedup();
    // The program exercises each source, so a source that stopped reaching the backend would drop
    // out of this list rather than pass unnoticed.
    assert_eq!(
        sources,
        [
            "default provider",
            "delegate convention",
            "function override",
            "property override",
            "secondary super constructor",
            "super call",
            "super constructor",
        ]
    );
    for (source, identity) in &carriers {
        assert!(
            frozen.contains(identity),
            "the {source} {identity:?} has no frozen fact"
        );
    }
}

#[test]
fn dependency_property_accessors_are_frozen_before_backend_realization() {
    let (callables, _, _, _) = frozen_facts(
        r#"import lib.Base

fun update(base: Base): Int {
    base.mutableSeed = base.seed
    return base.mutableSeed
}
"#,
    );
    assert_named(
        &callables,
        "getSeed",
        &[(type_name("lib/Base"), ExternalCallableKind::Member)],
    );
    assert_named(
        &callables,
        "getMutableSeed",
        &[(type_name("lib/Base"), ExternalCallableKind::Member)],
    );
    assert_named(
        &callables,
        "setMutableSeed",
        &[(type_name("lib/Base"), ExternalCallableKind::Member)],
    );
}

#[test]
fn an_identity_its_provider_cannot_answer_is_an_internal_error() {
    let mut ir = krusty::ir::IrFile::default();
    let target = ExternalCallableId::from_raw(3);
    ir.add_expr(krusty::ir::IrExpr::Call {
        callee: Box::new(krusty::ir::Callee::External {
            delegated_forwarder: None,
            target,
            default_provider: None,
            params: Vec::new(),
            ret: krusty::types::Ty::Unit,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: None,
        args: Vec::new(),
    });
    // A provider that publishes no dependency declarations assigned no identity.
    struct NoDependencies;
    impl krusty::symbol_source::SymbolSource for NoDependencies {}
    assert_eq!(
        CheckedBackendCallables::freeze(&ir, &NoDependencies).map(|_| ()),
        Err(DependencyFactError::UnknownCallable(target))
    );
}

#[test]
fn selected_singletons_are_frozen_per_call_edge_not_on_the_provider_base_record() {
    let target = ExternalCallableId::from_raw(3);
    let singleton = type_name("kotlin/Float$Companion");
    let inherited_singleton = type_name("fixture/InheritedCompanion");
    let mut ir = krusty::ir::IrFile::default();
    let receiver = ir.add_expr(krusty::ir::IrExpr::SingletonValue {
        classifier: singleton,
    });
    let call = ir.add_expr(krusty::ir::IrExpr::Call {
        callee: Box::new(krusty::ir::Callee::External {
            delegated_forwarder: None,
            target,
            default_provider: None,
            params: vec![Ty::Int],
            ret: Ty::Float,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: Some(receiver),
        args: Vec::new(),
    });
    ir.external_singleton_dispatches.insert(call, singleton);
    let inherited_receiver = ir.add_expr(krusty::ir::IrExpr::SingletonValue {
        classifier: inherited_singleton,
    });
    let inherited_call = ir.add_expr(krusty::ir::IrExpr::Call {
        callee: Box::new(krusty::ir::Callee::External {
            delegated_forwarder: None,
            target,
            default_provider: None,
            params: vec![Ty::Int],
            ret: Ty::Float,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: Some(inherited_receiver),
        args: Vec::new(),
    });
    ir.external_singleton_dispatches
        .insert(inherited_call, inherited_singleton);

    let declaration = krusty::libraries::LibraryCallable::library(
        singleton,
        "fromBits",
        vec![Ty::Int],
        Ty::Float,
        Ty::Float,
        "(I)F",
    );
    assert!(declaration.singleton_dispatch.is_none());
    let provider = SingleCallableProvider {
        identity: target,
        realization: krusty::libraries::ExternalCallableRealization {
            callable: declaration,
            kind: ExternalCallableKind::Member,
            declaration_owner: None,
            parameter_identities: Box::new([]),
            declaration_signature: None,
            dependency_callable: None,
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: None,
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            klib_compiled_function_parameters: None,
            target_scheme: None,
            companion_extension: false,
        },
    };

    let facts = CheckedBackendCallables::freeze(&ir, &provider)
        .expect("the selected dependency call freezes its declaration");
    assert!(facts
        .callable(target)
        .expect("the call has a frozen fact")
        .singleton_dispatch
        .is_none());
    assert_eq!(
        facts.singleton_dispatch(call),
        Some(krusty::libraries::SingletonDispatch {
            classifier: singleton
        })
    );
    assert_eq!(
        facts.singleton_dispatch(inherited_call),
        Some(krusty::libraries::SingletonDispatch {
            classifier: inherited_singleton
        }),
        "two inherited object selections sharing a declaration retain distinct call-edge facts"
    );
}

#[test]
fn a_klib_declaration_signature_is_frozen_with_its_callable() {
    use krusty::metadata::semantic::{
        KotlinFunction, KotlinFunctionTypeShape, KotlinPackage, KotlinType,
    };
    use krusty::symbol_source::{SymbolNamespace, SymbolSource};

    let println = KotlinFunction {
        name: "println".to_string(),
        receiver: None,
        params: vec![KotlinType::Class {
            internal: "kotlin/Any".to_string(),
            args: Vec::new(),
            nullable: true,
            shape: KotlinFunctionTypeShape::default(),
        }],
        ret: KotlinType::class("kotlin/Unit"),
        formals: Vec::new(),
        param_names: vec!["message".to_string()],
        param_defaults: vec![false],
        inline_modifiers: vec![krusty::types::InlineParameterModifier::None],
        vararg: None,
        visibility: krusty::types::Visibility::Public,
        modality: krusty::metadata::semantic::KotlinModality::Final,
        is_inline: false,
        has_reified_type_params: false,
        is_suspend: false,
        is_operator: false,
        is_infix: false,
        is_synthesized: false,
        is_expect: false,
        is_external: false,
        is_static: false,
        context_count: 0,
        context_kinds: Vec::new(),
        annotations: Vec::new(),
        annotation_applications: Vec::new(),
        return_value_status: Default::default(),
        contract: None,
        equality_bound: None,
    };
    let provider = krusty::klib_libraries::KlibLibraries::from_packages(vec![(
        vec!["kotlin".to_string(), "io".to_string()],
        KotlinPackage {
            functions: vec![println],
            ..KotlinPackage::default()
        },
    )])
    .expect("an in-memory kotlin.io package is signable");
    let target = provider
        .symbols(SymbolNamespace::Package(type_name("kotlin/io")), "println")
        .callables
        .functions()[0]
        .callable
        .external_identity
        .expect("a KLIB function carries its provider identity");
    let mut ir = krusty::ir::IrFile::default();
    ir.add_expr(krusty::ir::IrExpr::Call {
        callee: Box::new(krusty::ir::Callee::External {
            delegated_forwarder: None,
            target,
            default_provider: None,
            params: vec![Ty::nullable(Ty::obj("kotlin/Any"))],
            ret: Ty::Unit,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: None,
        args: Vec::new(),
    });

    let facts = CheckedBackendCallables::freeze(&ir, &provider)
        .expect("the KLIB provider answers for its identity");
    let fact = facts.callable(target).expect("the selected call is frozen");
    assert_eq!(
        fact.declaration_signature,
        provider
            .external_callable(target)
            .expect("realization")
            .declaration_signature
    );
    let Some(krusty::libraries::KlibDeclarationSignature::Public(signature)) =
        &fact.declaration_signature
    else {
        panic!("a top-level KLIB function freezes its public signature");
    };
    assert_eq!(signature.package().segments(), ["kotlin", "io"]);
    assert_eq!(signature.declaration().segments(), ["println"]);
    assert_eq!(
        signature.member_id().map(|id| id as i64),
        Some(-3_363_048_611_743_956_379)
    );
    assert_eq!(fact.kind, ExternalCallableKind::TopLevel);
}

#[test]
fn a_plugin_added_dependency_super_call_is_frozen_once() {
    let mut ir = krusty::ir::IrFile::default();
    let mut facts = CheckedBackendCallables::freeze(&ir, &krusty::libraries::EmptySymbolSource)
        .expect("an empty file has no dependency facts");
    let target = ExternalCallableId::from_raw(7);
    let owner = type_name("fixture/Legacy");
    let holder = krusty::libraries::NonvirtualCallRealization {
        owner: type_name("fixture/Legacy$DefaultImpls"),
        descriptor: "(Lfixture/Legacy;)I".to_string(),
    };
    ir.add_expr(krusty::ir::IrExpr::Call {
        callee: Box::new(krusty::ir::Callee::Super {
            qualifier: owner,
            owner,
            dispatch_owner: type_name("fixture/Child"),
            enclosing_dispatch: false,
            kind: krusty::ir::IrSuperCallKind::Function,
            name: "value".to_string(),
            params: Vec::new(),
            ret: Ty::Int,
            interface: true,
            realization: krusty::libraries::MemberRealization::Dispatch,
            descriptor: "()I".to_string(),
            declaration: Some(krusty::fir::ResolvedFunctionOverrideTarget::External(
                target,
            )),
            delegated_results: None,
            defaults: Vec::new(),
            source_member: None,
        }),
        dispatch_receiver: None,
        args: Vec::new(),
    });

    let mut declaration = krusty::libraries::LibraryCallable::library(
        owner,
        "value",
        Vec::new(),
        Ty::Int,
        Ty::Int,
        "()I",
    );
    declaration.physical_name = Some("value-platform".to_string().into());
    declaration.reflection_name = Some("value-reflected".to_string().into());
    declaration.owner_is_interface = true;
    declaration.nonvirtual_realization = Some(Box::new(holder.clone()));
    let realization = krusty::libraries::ExternalCallableRealization {
        callable: declaration,
        kind: ExternalCallableKind::Member,
        declaration_owner: None,
        parameter_identities: Box::new([]),
        declaration_signature: None,
        dependency_callable: None,
        direct_c_function: None,
        struct_member: None,
        klib_body_companion_receiver: None,
        klib_body_type_parameters: Box::new([]),
        klib_body_declaration_modifiers: None,
        klib_body_class_contract: None,
        klib_body_accessor: None,
        klib_body_vararg_index: None,
        klib_body_parameter_defaults: None,
        declares_parameter_defaults: false,
        default_parameters: Default::default(),
        composable_parameters: Default::default(),
        synthetic_parameters: Default::default(),
        klib_compiled_function_parameters: None,
        target_scheme: None,
        companion_extension: false,
    };
    let queries = std::cell::Cell::new(0);
    facts
        .freeze_plugin_super_callables(&ir, |identity| {
            queries.set(queries.get() + 1);
            (identity == target).then(|| realization.clone())
        })
        .expect("the plugin-selected identity has a provider record");
    assert_eq!(queries.get(), 1);
    let frozen = facts
        .callable(target)
        .expect("the plugin-selected identity is frozen");
    assert_eq!(frozen.name, "value");
    assert_eq!(frozen.physical_name.as_deref(), Some("value-platform"));
    assert_eq!(frozen.reflection_name.as_deref(), Some("value-reflected"));
    assert_eq!(frozen.nonvirtual_realization.as_deref(), Some(&holder));

    facts
        .freeze_plugin_super_callables(&ir, |_| {
            panic!("a frozen identity must not be queried again")
        })
        .expect("re-freezing a finalized IR preserves the original fact");
}

#[test]
fn a_property_its_provider_cannot_answer_is_an_internal_error() {
    let mut ir = krusty::ir::IrFile::default();
    let property = ExternalPropertyId::from_raw(5);
    ir.exprs.push(krusty::ir::IrExpr::Checked(Box::new(
        krusty::ir::IrCheckedOperation::ExternalPropertyRead {
            target: property,
            dispatch: krusty::ir::IrPropertyDispatch::Ordinary,
            receiver: None,
            arguments: Vec::new(),
            parameters: Vec::new(),
            result: krusty::types::Ty::Int,
            substitutions: Vec::new(),
            source_receiver: None,
        },
    )));
    assert_eq!(
        CheckedBackendCallables::freeze(&ir, &krusty::libraries::EmptySymbolSource).map(|_| ()),
        Err(DependencyFactError::UnknownProperty(property))
    );
}

#[test]
fn every_carrier_of_a_dependency_property_is_frozen_with_its_accessors() {
    // The recorder asserts that every referenced property's fact equals the provider's record and
    // that each of its accessors has a frozen callable fact; this test pins that every carrier of a
    // property identity reaches it.
    let (_, properties, _, carriers) = frozen_facts(SOURCES);
    let mut sources = carriers
        .iter()
        .map(|(source, _)| *source)
        .collect::<Vec<_>>();
    sources.sort_unstable();
    sources.dedup();
    assert_eq!(
        sources,
        ["property read", "property reference", "property write"]
    );
    for (source, identity) in &carriers {
        assert!(
            properties.iter().any(|(property, _)| property == identity),
            "the {source} {identity:?} has no frozen fact"
        );
    }
}

#[test]
fn a_value_class_storage_property_keeps_its_provider_flag() {
    let (_, properties, _, _) = frozen_facts(SOURCES);
    let mut storage = properties
        .iter()
        .map(|(_, fact)| {
            (
                fact.name.as_ref(),
                fact.owner,
                fact.result,
                fact.declares_value_class_storage,
            )
        })
        .filter(|(name, ..)| matches!(*name, "value" | "tag"))
        .collect::<Vec<_>>();
    storage.sort_by_key(|(name, ..)| *name);
    assert_eq!(
        storage,
        [
            ("tag", type_name("lib/Base"), Ty::String, false),
            ("value", type_name("lib/Meters"), Ty::Int, true),
        ]
    );
}
