//! The KLIB target: a module compiled to a Kotlin library instead of to code.
//!
//! A KLIB is what a non-JVM dependency is distributed as, and what a dependent compilation reads its
//! declarations from. This backend writes one `PackageFragment` per checked file, from the same
//! declaration records the JVM `@Metadata` is built from, and lays the fragments out as a library
//! ([`super::write`]). Supported inline templates additionally use Kotlin 2.4's standard prepared
//! inline-function IR component. Both run before target lowering: a library records checked Kotlin
//! declarations and target-neutral inline bodies, not a target's realization of them.

use crate::backend::{
    Artifact, Backend, BackendClassifierSource, CheckedIrFile, DependencyExportSignatures,
    DependencyMetadata,
};
use crate::compilation_target::CompilationTarget;
use crate::diag::DiagSink;
use crate::ir::{IrClass, IrFile};
use crate::metadata::class_declarations::{ClassTailOptions, FunctionOrigin, PropertyOrigin};
use crate::metadata::declaration_records;
use crate::metadata::id_signature::{
    constructor_signature, package_function_signature, package_property_accessor_signature,
    MetadataAccessor, MetadataClass, MetadataContainer,
};
use crate::metadata::klib_fragment::{
    package_fragment_with_classifier_applications, KlibClass, KlibFileMembers,
};
use crate::metadata::semantic::parse_package_fragment_checked;

use crate::klib::write::{KlibPlatform, KlibStamp, KlibWriter};

/// The prefix of every construct this backend declines; what follows names the construct.
pub const DECLINE_PREFIX: &str = "krusty: the KLIB writer does not support ";

/// Writes a module as a KLIB.
#[derive(Clone)]
pub struct KlibBackend {
    platform: KlibPlatform,
    stamp: KlibStamp,
    native_target: Option<NativeKlibTarget>,
    annotations_in_metadata: bool,
    /// The `unique_name` of each library the module was compiled against, which its manifest
    /// records as `depends`.
    dependencies: Vec<String>,
    /// A library a program links must carry the module's complete executable IR; metadata alone
    /// leaves its functions without bodies.
    requires_executable_ir: bool,
}

/// One validated pairing of krusty's target model with Kotlin/Native's serialized identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct NativeKlibTarget {
    target: crate::native_target::NativeTarget,
    konan_name: &'static str,
}

impl NativeKlibTarget {
    fn konan_name(self) -> &'static str {
        debug_assert_eq!(self.target.konan_name(), Some(self.konan_name));
        self.konan_name
    }
}

/// Why a metadata sink cannot be bound to one concrete Kotlin/Native target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KlibTargetBindingError {
    NonNativePlatform(KlibPlatform),
    UnsupportedNativeTarget(crate::native_target::NativeTarget),
}

impl std::fmt::Display for KlibTargetBindingError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonNativePlatform(platform) => write!(
                formatter,
                "cannot bind Native target metadata to {platform:?} KLIB output"
            ),
            Self::UnsupportedNativeTarget(target) => {
                write!(formatter, "Kotlin/Native has no target for {target}")
            }
        }
    }
}

impl std::error::Error for KlibTargetBindingError {}

impl KlibBackend {
    /// A library for `platform`, stamped with the compilation's finalized versions.
    pub fn new(platform: KlibPlatform, stamp: KlibStamp) -> Self {
        Self {
            platform,
            stamp,
            native_target: None,
            annotations_in_metadata: true,
            dependencies: Vec::new(),
            requires_executable_ir: false,
        }
    }

    /// Decline a module whose executable IR the writer cannot serialize completely, instead of
    /// writing metadata a consumer cannot link: the library is for a program to link.
    pub fn requiring_executable_ir(mut self) -> Self {
        self.requires_executable_ir = true;
        self
    }

    /// Record the libraries (by manifest `unique_name`) the module was compiled against, as the
    /// manifest's `depends` lists them.
    pub fn with_dependencies(mut self, dependencies: Vec<String>) -> Self {
        self.dependencies = dependencies;
        self
    }

    /// Bind Native library output to the exact target selected by executable emission.
    ///
    /// [`Self::new`] remains target-neutral for metadata-only KLIBs. This boundary accepts only a
    /// Native platform and a target Kotlin/Native itself names; it never substitutes the host.
    pub fn with_native_target(
        mut self,
        target: crate::native_target::NativeTarget,
    ) -> Result<Self, KlibTargetBindingError> {
        if self.platform != KlibPlatform::Native {
            return Err(KlibTargetBindingError::NonNativePlatform(self.platform));
        }
        let konan_name = target
            .konan_name()
            .ok_or(KlibTargetBindingError::UnsupportedNativeTarget(target))?;
        self.native_target = Some(NativeKlibTarget { target, konan_name });
        Ok(self)
    }

    /// kotlinc's `AnnotationsInMetadata` language feature (on from Kotlin 2.4).
    pub fn with_annotations_in_metadata(mut self, enabled: bool) -> Self {
        self.annotations_in_metadata = enabled;
        self
    }

    fn target(&self) -> CompilationTarget {
        match self.platform {
            KlibPlatform::Native => CompilationTarget::Native,
            KlibPlatform::WasmJs => CompilationTarget::WasmJs,
            KlibPlatform::WasmWasi => CompilationTarget::WasmWasi,
        }
    }

    fn record_file(
        &self,
        file: &mut CheckedIrFile<'_>,
        state: &mut KlibModule,
        diags: &mut DiagSink,
    ) -> DependencyExportSignatures {
        let ir = &file.ir;
        let classes = match library_classes(ir) {
            Ok(classes) => classes,
            Err(error) => {
                diags.error(
                    crate::diag::Span::new(0, 0),
                    format!("{DECLINE_PREFIX}class metadata name: {error}"),
                );
                return DependencyExportSignatures::default();
            }
        };
        if let Some(construct) = classes
            .iter()
            .find_map(|&class| unsupported_class_construct(ir, class))
        {
            diags.error(
                crate::diag::Span::new(0, 0),
                format!("{DECLINE_PREFIX}{construct} yet"),
            );
            return DependencyExportSignatures::default();
        }
        let stem = &file.stems[file.source.raw() as usize];
        // Fragments record the file's simple name; a logical source path keeps only its last part.
        let simple_stem = stem.rsplit(['/', '\\']).next().unwrap_or(stem);
        let members = KlibFileMembers {
            file_name: format!("{simple_stem}.kt"),
            functions: ir
                .package_functions
                .iter()
                .map(|declaration| declaration_records::package_function(ir, declaration))
                .collect(),
            properties: ir
                .package_properties
                .iter()
                .map(|declaration| {
                    declaration_records::package_property(
                        ir,
                        declaration,
                        declared_setter(ir, declaration),
                    )
                })
                .collect(),
            constants: ir
                .package_properties
                .iter()
                .map(|declaration| constant_value(ir, declaration))
                .collect(),
            aliases: ir
                .package_type_aliases
                .iter()
                .map(declaration_records::package_alias)
                .collect(),
        };
        let package = ir.package.clone().unwrap_or_default();
        let segments = package
            .split('.')
            .filter(|segment| !segment.is_empty())
            .collect::<Vec<_>>();
        // A library serializes each class's declaration record exactly as the handoff built it.
        let Some(records) = classes
            .iter()
            .map(|class| {
                ir.class_declarations
                    .get(&class.fq_name_id())
                    .and_then(Option::as_ref)
            })
            .collect::<Option<Vec<_>>>()
        else {
            diags.error(
                crate::diag::Span::new(0, 0),
                format!("{DECLINE_PREFIX}this class shape yet"),
            );
            return DependencyExportSignatures::default();
        };
        let annotation_defaults_in_metadata =
            crate::metadata::annotation_defaults::supported(self.stamp.metadata_version);
        if annotation_defaults_in_metadata {
            for record in &records {
                if let Some(parameter) = record.missing_annotation_default() {
                    diags.error(
                        crate::diag::Span::new(0, 0),
                        format!(
                            "{DECLINE_PREFIX}annotation default metadata for {}.{parameter}: missing normalized element value",
                            record.classifier().render()
                        ),
                    );
                    return DependencyExportSignatures::default();
                }
            }
        }
        let constants = records
            .iter()
            .map(|record| {
                record
                    .prop_origins
                    .iter()
                    .map(|origin| match origin {
                        PropertyOrigin::Constant(storage) => static_constant(ir, *storage),
                        PropertyOrigin::Declared(_)
                        | PropertyOrigin::MemberExtension(_)
                        | PropertyOrigin::CompanionBlock(_) => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let secondary_constructors = records
            .iter()
            .map(|record| record.secondary_constructors())
            .collect::<Vec<_>>();
        let nested = records
            .iter()
            .map(|record| record.nested())
            .collect::<Vec<_>>();
        let enum_entries = records
            .iter()
            .map(|record| record.enum_entries())
            .collect::<Vec<_>>();
        let classifier_application = |classifier| {
            crate::metadata::classifier_applications::classifier_application(
                ir,
                &file.classifiers,
                classifier,
            )
        };
        let declaration_names = |key| file.classifiers.classifier_declaration_name(key);
        let approximate =
            |ty| crate::metadata::declaration_approximation::approximate(&file.classifiers, ty);
        let tails = records
            .iter()
            .zip(secondary_constructors.iter().zip(&nested))
            .map(|(record, (secondary, nested))| {
                record.tail(
                    ClassTailOptions {
                        reference: ir.reference,
                        param_assertions: false,
                        annotations_in_metadata: self.annotations_in_metadata,
                        annotation_defaults_in_metadata,
                        compiler_version_requirement: None,
                        intersection: Some(&approximate),
                        classifier_applications: &classifier_application,
                        primary_ctor_annotations: None,
                        declaration_names: Some(&declaration_names),
                    },
                    secondary,
                    nested,
                )
            })
            .collect::<Vec<_>>();
        let class_ids = match records
            .iter()
            .zip(&tails)
            .map(|(record, tail)| {
                let classifier = record.classifier();
                if tail.local_classifiers.contains(&classifier) {
                    Ok(crate::metadata::class_id::ResolvedClassId::local(
                        classifier,
                    ))
                } else {
                    crate::metadata::class_id::ResolvedClassId::resolve(
                        crate::libraries::ClassifierDeclarationKey::Ordinary(classifier),
                        &|key| file.classifiers.classifier_declaration_name(key),
                    )
                }
            })
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(names) => names,
            Err(error) => {
                diags.error(
                    crate::diag::Span::new(0, 0),
                    format!("{DECLINE_PREFIX}class metadata name: {error}"),
                );
                return DependencyExportSignatures::default();
            }
        };
        let declarations = records
            .iter()
            .zip(&tails)
            .zip(enum_entries.iter().zip(&constants))
            .zip(&class_ids)
            .map(
                |(((record, tail), (entries, constants)), class_id)| KlibClass {
                    declaration: record.declaration(class_id, tail, entries),
                    constants,
                    in_source_file: record.has_source_file(),
                },
            )
            .collect::<Vec<_>>();
        let fragment = match package_fragment_with_classifier_applications(
            &segments,
            &members,
            &declarations,
            self.annotations_in_metadata,
            ir.reference,
            crate::metadata::MetadataTypeLookups {
                declaration_names: Some(&declaration_names),
                intersection_approximation: Some(&approximate),
                classifier_applications: &classifier_application,
                ..crate::metadata::MetadataTypeLookups::default()
            },
        ) {
            Ok(fragment) => fragment,
            Err(error) => {
                diags.error(
                    crate::diag::Span::new(0, 0),
                    format!("{DECLINE_PREFIX}class metadata name: {error}"),
                );
                return DependencyExportSignatures::default();
            }
        };
        let Some(mut package_exports) =
            package_exports(ir, file.module_name, &segments, &fragment, diags)
        else {
            return DependencyExportSignatures::default();
        };
        // Metadata describes the declarations as the source wrote them. The IR is what
        // kotlinc serializes after its compiler plugins ran, so the plugins realize what they
        // declared before the IR is collected, and the declarations they rewrote are signed from
        // the physical shape they gave them.
        let class_names = classes
            .iter()
            .map(|class| class.fq_name)
            .collect::<Vec<_>>();
        let stem = stem.clone();
        file.realize_plugins();
        let ir = &file.ir;
        let Some(classes) = class_names
            .iter()
            .map(|name| {
                ir.class_id_by_name(*name)
                    .and_then(|class| ir.classes.get(class as usize))
            })
            .collect::<Option<Vec<_>>>()
        else {
            diags.error(
                crate::diag::Span::new(0, 0),
                "internal error: a compiler plugin removed a library class",
            );
            return DependencyExportSignatures::default();
        };
        let ir_package: Vec<_> = segments
            .iter()
            .map(|segment| (*segment).to_owned())
            .collect();
        let rewritten = ir
            .package_functions
            .iter()
            .map(|source| (None, source.function))
            .chain(
                package_exports
                    .declarations
                    .functions()
                    .filter_map(|function| {
                        let owner = ir.functions.get(function as usize)?.dispatch_receiver?;
                        Some((Some(owner), function))
                    })
                    .collect::<Vec<_>>(),
            )
            .filter(|(_, function)| ir.plugin_extended_signatures.contains(function))
            .collect::<Vec<_>>();
        for (owner, function) in rewritten {
            match super::physical_signatures::physical_signature(
                ir,
                &package_exports.declarations,
                &ir_package,
                owner,
                function,
            ) {
                Ok(signature) => package_exports
                    .declarations
                    .realize_physical(function, signature),
                Err(error) => {
                    diags.error(
                        crate::diag::Span::new(0, 0),
                        format!(
                            "{DECLINE_PREFIX}a function rewritten by a compiler plugin: {error}"
                        ),
                    );
                    return DependencyExportSignatures::default();
                }
            }
        }
        let file_name = format!("{simple_stem}.kt");
        // What another file of the module names this file's classes by.
        for (index, class) in ir.classes.iter().enumerate() {
            if let Some(identity) = package_exports
                .executables
                .classifier(index as crate::ir::ClassId)
            {
                state
                    .module_functions
                    .insert_class(class.fq_name, identity.signature.clone());
            }
        }
        // What another file of the module calls this file's functions by. A generic function is
        // left out: a call of it passes type arguments common IR does not record yet.
        for (callable, function) in &ir.checked_callable_functions {
            let generic = ir
                .signatures
                .get(function)
                .is_some_and(|generic| !generic.type_params.is_empty());
            if let (
                Some((super::body_tree::CallTarget::Public(signature), _)),
                Some(declared),
                false,
            ) = (
                package_exports.declarations.get(*function),
                ir.functions.get(*function as usize),
                generic,
            ) {
                state
                    .module_functions
                    .insert(*callable, (signature.clone(), declared.dispatch_receiver));
            }
        }
        let checked_dependencies = file.klib_dependency_inline_bodies.and_then(|prepare| {
            let roots = super::dependency_inline_bodies::serialized_roots(
                ir,
                &classes,
                &package_exports.declarations,
            );
            prepare(ir, &roots)
        });
        let dependency_inline_bodies = checked_dependencies
            .as_ref()
            .map(super::dependency_inline_bodies::DependencyInlineBodies::new);
        let facts = super::inline_ir::BodyFacts {
            classifiers: &file.classifiers,
            callables: &file.callables,
            builtins: super::inline_ir::builtin_operators(),
            exports: &package_exports.executables,
            inline_file: file.klib_first_stage_inlining.then_some(file_name.as_str()),
            dependency_inline_bodies: dependency_inline_bodies.as_ref(),
        };
        let inline_functions =
            super::inline_ir::collect(ir, &file_name, &package_exports.declarations, &facts);
        let prepared_classes = super::class_ir::collect(
            ir,
            &file_name,
            &classes,
            &package_exports.declarations,
            &facts,
        );
        let properties = super::property_ir::package_properties(
            ir,
            &file_name,
            &package_exports.declarations,
            &facts,
        );
        let functions = inline_functions
            .iter()
            .filter(|function| function.dispatch_receiver.is_none())
            .cloned()
            .collect::<Vec<_>>();
        // Ordinary IR is an all-or-nothing module channel: it is published only while every
        // metadata declaration of every file of the module is one of the exact serialized
        // declarations. Otherwise the module retains the independently valid prepared component
        // without claiming that it is the module's complete body graph. A type alias is not among
        // them: kotlinc records it in metadata only, and a body's types are already expanded.
        let complete = ir.package_functions.len() == functions.len();
        state.ordinary = match (
            state.ordinary.take(),
            complete,
            prepared_classes,
            properties,
        ) {
            (Some(mut files), true, Some(classes), Some(properties)) => {
                files.push(super::inline_ir::MainFile {
                    file_name: file_name.clone(),
                    package: ir_package.clone(),
                    functions,
                    classes,
                    properties,
                });
                Some(files)
            }
            _ => None,
        };
        if self.requires_executable_ir && state.ordinary.is_none() {
            // Name the first declaration the writer declines, so the construct is the diagnostic's
            // subject. Functions come first because a function the writer declines is also among
            // the ones a class or property body calls.
            let declined = ir
                .package_functions
                .iter()
                .find(|function| {
                    // A prepared function is the same declaration by its place in the file,
                    // never by name: an overload the writer serializes must not hide one it
                    // declines.
                    let order = ir.facts(function.function).source_order.as_ref().copied();
                    !inline_functions
                        .iter()
                        .any(|prepared| order.is_some() && prepared.source_order == order)
                })
                .map(|function| format!("the function `{}`", function.name))
                .or_else(|| {
                    super::property_ir::declined_package_property(
                        ir,
                        &file_name,
                        &package_exports.declarations,
                        &facts,
                    )
                    .map(|name| format!("the property `{name}`"))
                })
                .or_else(|| {
                    super::class_ir::declined_class(
                        ir,
                        &file_name,
                        &classes,
                        &package_exports.declarations,
                        &facts,
                    )
                    .map(|name| format!("the class `{name}`"))
                })
                .unwrap_or_else(|| "its top-level functions, properties and classes".to_owned());
            diags.error(
                crate::diag::Span::new(0, 0),
                format!(
                    "{DECLINE_PREFIX}a library whose complete executable IR it cannot serialize: \
                     {declined}"
                ),
            );
            return DependencyExportSignatures::default();
        }
        if !inline_functions.is_empty() {
            state.prepared_files.push(super::inline_ir::PreparedFile {
                source_path: stem.clone(),
                file_name,
                package: ir_package,
                functions: inline_functions,
            });
        }
        state.fragments.push((package, fragment));
        package_exports.executables
    }

    /// Declines a library whose executable IR is required while a call between its files does
    /// not link, which would leave the whole module's ordinary IR unwritten.
    fn check_links(&self, state: &KlibModule, diags: &mut DiagSink) {
        let module = &state.module_functions;
        let links = state
            .prepared_files
            .iter()
            .flat_map(|file| &file.functions)
            .all(|function| function.links(module))
            && state
                .ordinary
                .iter()
                .flatten()
                .all(|file| file.links(module));
        if self.requires_executable_ir && !links {
            diags.error(
                crate::diag::Span::new(0, 0),
                format!(
                    "{DECLINE_PREFIX}a library whose complete executable IR it cannot serialize: \
                     a call between its files to a generic or inherited function"
                ),
            );
        }
    }

    fn finish(&self, mut state: KlibModule, module_name: &str) -> Vec<Artifact> {
        let mut writer = KlibWriter::new(module_name, self.stamp, self.platform);
        if let Some(target) = self.native_target {
            writer.set_property("native_targets", target.konan_name());
        }
        for (package, fragment) in state.fragments {
            writer.add_fragment(&package, fragment);
        }
        let module = std::rc::Rc::new(std::mem::take(&mut state.module_functions));
        // A prepared copy that calls another file's function it cannot name is not written, as
        // one this writer cannot translate is not.
        let mut prepared_links = true;
        for file in &mut state.prepared_files {
            let count = file.functions.len();
            file.functions.retain(|function| function.links(&module));
            prepared_links &= count == file.functions.len();
        }
        let ordinary = prepared_links
            .then_some(state.ordinary)
            .flatten()
            .filter(|files| files.iter().all(|file| file.links(&module)))
            .map(|mut files| {
                // kotlinc lists a module's files sorted by their paths, whatever order its sources
                // were given in. Every file of a module this writer names by its file name alone,
                // the order of one directory's paths.
                files.sort_by(|left, right| left.file_name.cmp(&right.file_name));
                files
            });
        let inline_ir = super::inline_ir::artifacts(
            &state.prepared_files,
            ordinary.as_deref().unwrap_or_default(),
            &module,
            self.stamp.compiler,
        );
        // The serialized inline-function types use Kotlin built-ins, so a library that carries
        // them depends on the platform's built-ins module, the standard edge a full KLIB records.
        let builtins = (!inline_ir.is_empty()).then_some(match self.platform {
            KlibPlatform::Native => "stdlib",
            KlibPlatform::WasmJs | KlibPlatform::WasmWasi => "kotlin",
        });
        let mut depends = Vec::new();
        for name in builtins
            .into_iter()
            .chain(self.dependencies.iter().map(String::as_str))
        {
            if !depends.contains(&name) {
                depends.push(name);
            }
        }
        if !depends.is_empty() {
            writer.set_property("depends", &depends.join(" "));
        }
        for (path, bytes) in inline_ir {
            writer.add_file(&path, bytes);
        }
        writer.entries()
    }
}

/// What the backend accumulates across the files of one module: each file's fragment and the
/// package it declares into, in compilation order.
pub struct KlibModule {
    fragments: Vec<(String, Vec<u8>)>,
    prepared_files: Vec<super::inline_ir::PreparedFile>,
    /// The module's source files in compilation order (the finished library lists them sorted by
    /// name), while every declaration of each is written; `None` once one is not.
    ordinary: Option<Vec<super::inline_ir::MainFile>>,
    /// What the module's files publish for the calls between them.
    module_functions: super::body_tree::ModuleFunctions,
}

impl Default for KlibModule {
    fn default() -> Self {
        Self {
            fragments: Vec::new(),
            prepared_files: Vec::new(),
            ordinary: Some(Vec::new()),
            module_functions: Default::default(),
        }
    }
}

impl Backend for KlibBackend {
    fn writes_klib_ir(&self) -> bool {
        true
    }

    type State = KlibModule;

    fn compilation_target(&self) -> CompilationTarget {
        self.target()
    }

    // kotlinc serializes a call to a dependency's public inline function as a call: the program
    // linking the library inlines that function's prepared copy, the one its link keeps.
    fn expands_dependency_inline_calls(&self) -> bool {
        false
    }

    // kotlinc serializes a call to a same-module inline function as a call too: the IR before its
    // inliner runs. The calls whose shape cannot stay one are expanded for a named reason.
    fn same_module_inlining(&self) -> crate::ir::SameModuleInlining {
        crate::ir::SameModuleInlining::CompiledBodies
    }

    fn lower_ir_file(
        &self,
        mut file: CheckedIrFile<'_>,
        state: &mut Self::State,
        diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        let _ = self.record_file(&mut file, state, diags);
        Vec::new()
    }

    fn check_module(&self, state: &Self::State, diags: &mut DiagSink) {
        self.check_links(state, diags);
    }

    fn finalize(&self, state: Self::State, module_name: &str) -> Vec<Artifact> {
        self.finish(state, module_name)
    }
}

impl DependencyMetadata for KlibBackend {
    fn writes_klib_ir(&self) -> bool {
        true
    }

    type State = KlibModule;

    fn compilation_target(&self) -> CompilationTarget {
        self.target()
    }

    fn record_ir_file(
        &self,
        file: &mut CheckedIrFile<'_>,
        state: &mut Self::State,
        diags: &mut DiagSink,
    ) -> DependencyExportSignatures {
        self.record_file(file, state, diags)
    }

    fn check_module(&self, state: &Self::State, diags: &mut DiagSink) {
        self.check_links(state, diags);
    }

    fn finalize(&self, state: Self::State, module_name: &str) -> Vec<Artifact> {
        self.finish(state, module_name)
    }
}

/// Exact callable identities published by this file's generated fragment.
///
/// Decode the bytes the dependency will actually read, then sign those declarations through the
/// same identity algorithm as `KlibLibraries`. Declaration order joins the decoded metadata back
/// to the stable common-IR callable ids that produced it; no spelling participates in the join.
struct PackageExports {
    executables: DependencyExportSignatures,
    declarations: super::inline_ir::DeclarationSignatures,
}

fn package_exports(
    ir: &IrFile,
    module_name: &str,
    package: &[&str],
    fragment: &[u8],
    diags: &mut DiagSink,
) -> Option<PackageExports> {
    let decoded = match parse_package_fragment_checked(fragment) {
        Ok(decoded) => decoded,
        Err(error) => {
            diags.internal_error(
                crate::diag::Span::new(0, 0),
                format!("internal error: cannot decode generated KLIB metadata: {error}"),
            );
            return None;
        }
    };
    if decoded.functions.len() != ir.package_functions.len()
        || decoded.properties.len() != ir.package_properties.len()
    {
        diags.internal_error(
            crate::diag::Span::new(0, 0),
            "internal error: generated KLIB metadata changed package declaration order",
        );
        return None;
    }
    let package = package
        .iter()
        .map(|segment| (*segment).to_string())
        .collect::<Vec<_>>();
    let container = MetadataContainer {
        package: &package,
        classes: &[],
        native_interop_library: false,
    };
    let mut exports = DependencyExportSignatures::default();
    let mut declarations = super::inline_ir::DeclarationSignatures::default();
    for (source, declaration) in ir.package_functions.iter().zip(&decoded.functions) {
        let signature = match package_function_signature(container, declaration) {
            Ok(signature) => signature,
            Err(error) => {
                diags.internal_error(
                    crate::diag::Span::new(0, 0),
                    format!("internal error: cannot sign generated KLIB function: {error}"),
                );
                return None;
            }
        };
        if source.visibility == crate::types::Visibility::Private {
            declarations.record_file_private(source.function, signature);
            continue;
        }
        declarations.record(source.function, signature.clone(), None);
        if declaration.is_inline {
            match super::prepared_inline::prepared_signature(
                ir,
                &package,
                source.function,
                None,
                declaration.vararg,
            ) {
                Some(Ok(prepared)) => declarations.record_prepared(source.function, prepared),
                Some(Err(error)) => {
                    diags.internal_error(
                        crate::diag::Span::new(0, 0),
                        format!("internal error: cannot sign a prepared inline copy: {error}"),
                    );
                    return None;
                }
                None => {}
            }
        }
        // Metadata retains inline templates and bodyless declarations because a dependent
        // frontend needs their semantic declarations (and, for an inline function, its KLIB
        // body). The target registry is narrower: it may publish only code this source unit
        // actually emits.
        if crate::backend::has_standalone_dependency_code(ir, source.function) {
            exports.record_callable(
                source.function,
                crate::libraries::KlibDependencyCallable {
                    module: module_name.to_owned(),
                    declaration: crate::libraries::KlibDeclarationSignature::Public(signature),
                },
            );
        }
    }
    for (source, declaration) in ir.package_properties.iter().zip(&decoded.properties) {
        if source.visibility == crate::types::Visibility::Private {
            continue;
        }
        let Some(layout) = ir.local_property_layouts.get(&source.property) else {
            continue;
        };
        let (getter, setter) = match layout {
            crate::ir::IrLocalPropertyLayout::TopLevelStorage { getter, setter, .. } => {
                (*getter, *setter)
            }
            crate::ir::IrLocalPropertyLayout::TopLevelAccessor { getter, setter, .. } => {
                (Some(*getter), *setter)
            }
            crate::ir::IrLocalPropertyLayout::Member { .. }
            | crate::ir::IrLocalPropertyLayout::MemberExtension { .. } => continue,
        };
        match package_property_accessor_signature(container, declaration, MetadataAccessor::Getter)
        {
            Ok(signature) => exports.record_property_declaration(
                source.property,
                crate::libraries::KlibDependencyCallable {
                    module: module_name.to_owned(),
                    declaration: crate::libraries::KlibDeclarationSignature::Accessor(signature),
                },
            ),
            Err(error) => {
                diags.internal_error(
                    crate::diag::Span::new(0, 0),
                    format!("internal error: cannot sign generated KLIB property: {error}"),
                );
                return None;
            }
        }
        for (callable, accessor) in [
            getter.map(|getter| (getter, MetadataAccessor::Getter)),
            setter.map(|setter| (setter, MetadataAccessor::Setter)),
        ]
        .into_iter()
        .flatten()
        {
            let signature =
                match package_property_accessor_signature(container, declaration, accessor) {
                    Ok(signature) => signature,
                    Err(error) => {
                        diags.internal_error(
                            crate::diag::Span::new(0, 0),
                            format!(
                            "internal error: cannot sign generated KLIB property accessor: {error}"
                        ),
                        );
                        return None;
                    }
                };
            if crate::backend::has_standalone_dependency_code(ir, callable) {
                exports.record_callable(
                    callable,
                    crate::libraries::KlibDependencyCallable {
                        module: module_name.to_owned(),
                        declaration: crate::libraries::KlibDeclarationSignature::Accessor(
                            signature,
                        ),
                    },
                );
            }
        }
        if let crate::ir::IrLocalPropertyLayout::TopLevelStorage {
            storage,
            getter,
            setter,
            qualifier: None,
        } = layout
        {
            let Some(storage) = ir.statics.get(*storage as usize) else {
                diags.internal_error(
                    crate::diag::Span::new(0, 0),
                    "internal error: a package property has no checked storage",
                );
                return None;
            };
            let ordinary_storage = source.has_backing_field
                && !source.is_const
                && !declaration.is_const
                && !declaration.is_external
                && !declaration.is_expect
                && storage.owner.is_none()
                && !storage.property_delegate;
            let default_getter = ordinary_storage
                && getter.is_none()
                && storage.accessors.getter == crate::ir::IrStaticAccessor::Default
                && declaration.getter_modifiers.is_default
                && !declaration.getter_modifiers.is_external
                && declaration.getter_modifiers.visibility != crate::types::Visibility::Private;
            if default_getter {
                let identity = match package_property_accessor_signature(
                    container,
                    declaration,
                    MetadataAccessor::Getter,
                ) {
                    Ok(signature) => crate::libraries::KlibDependencyCallable {
                        module: module_name.to_owned(),
                        declaration: crate::libraries::KlibDeclarationSignature::Accessor(
                            signature,
                        ),
                    },
                    Err(error) => {
                        diags.internal_error(
                            crate::diag::Span::new(0, 0),
                            format!(
                                "internal error: cannot sign generated KLIB property getter: {error}"
                            ),
                        );
                        return None;
                    }
                };
                exports.record_property_accessor(
                    crate::backend::ExportedPropertyAccessor::Getter(source.property),
                    identity,
                );
            }
            let default_setter = ordinary_storage
                && source.mutable
                && source.setter_visibility != crate::types::Visibility::Private
                && setter.is_none()
                && storage.accessors.setter == crate::ir::IrStaticAccessor::Default
                && declaration.is_var
                && declaration.setter_modifiers.is_default
                && declaration.setter_modifiers.visibility != crate::types::Visibility::Private
                && !declaration.setter_modifiers.is_external;
            if default_setter {
                let identity = match package_property_accessor_signature(
                    container,
                    declaration,
                    MetadataAccessor::Setter,
                ) {
                    Ok(signature) => crate::libraries::KlibDependencyCallable {
                        module: module_name.to_owned(),
                        declaration: crate::libraries::KlibDeclarationSignature::Accessor(
                            signature,
                        ),
                    },
                    Err(error) => {
                        diags.internal_error(
                            crate::diag::Span::new(0, 0),
                            format!(
                                "internal error: cannot sign generated KLIB property setter: {error}"
                            ),
                        );
                        return None;
                    }
                };
                exports.record_property_accessor(
                    crate::backend::ExportedPropertyAccessor::Setter(source.property),
                    identity,
                );
            }
        }
    }
    if let Err(error) = record_class_function_exports(
        ir,
        module_name,
        &package,
        &decoded,
        &mut exports,
        &mut declarations,
    ) {
        diags.internal_error(
            crate::diag::Span::new(0, 0),
            format!("internal error: cannot sign generated KLIB class function: {error}"),
        );
        return None;
    }
    Some(PackageExports {
        executables: exports,
        declarations,
    })
}

/// Record the target bodies behind the exact member-function identities this fragment publishes.
///
/// The declaration record and decoded fragment retain the same metadata order. Joining them here
/// keeps the source `FunId` beside the identity a dependent provider will reconstruct, without
/// asking a backend to recover a member from its spelling or signature.
fn record_class_function_exports(
    ir: &IrFile,
    module_name: &str,
    package: &[String],
    decoded: &crate::metadata::semantic::KotlinPackage,
    exports: &mut DependencyExportSignatures,
    declarations: &mut super::inline_ir::DeclarationSignatures,
) -> Result<(), String> {
    let source_classes = library_classes(ir).map_err(|error| error.to_string())?;
    if source_classes.len() != decoded.class_order.len() {
        return Err("generated KLIB metadata changed class declaration order".to_string());
    }
    for (source, name) in source_classes.into_iter().zip(&decoded.class_order) {
        let record = ir
            .class_declarations
            .get(&source.fq_name_id())
            .and_then(Option::as_ref)
            .ok_or_else(|| format!("class {} has no declaration record", source.fq_name()))?;
        let class = decoded
            .classes
            .get(name)
            .ok_or_else(|| format!("decoded class {name} is absent"))?;
        if class.functions.len() != record.method_origins.len() {
            return Err(format!(
                "class {name} changed function declaration order ({} decoded, {} recorded)",
                class.functions.len(),
                record.method_origins.len()
            ));
        }
        let Some(chain) = metadata_class_chain(package, name, &decoded.classes)? else {
            continue;
        };
        let (own, enclosing) = chain
            .split_last()
            .ok_or_else(|| format!("class {name} has no metadata class chain"))?;
        let class_id = ir
            .class_id_by_name(source.fq_name_id())
            .ok_or_else(|| format!("class {name} has no checked IR declaration"))?;
        exports.record_classifier(
            class_id,
            crate::libraries::KlibClassIdentity {
                module: module_name.to_owned(),
                signature: crate::metadata::id_signature::metadata_class_signature(
                    MetadataContainer {
                        package,
                        classes: enclosing,
                        native_interop_library: false,
                    },
                    *own,
                ),
            },
        );
        declarations.record_class_scope(
            source.fq_name_id(),
            chain.iter().map(|class| class.name.to_owned()).collect(),
        );
        let container = MetadataContainer {
            package,
            classes: &chain,
            native_interop_library: false,
        };
        if source.is_enum {
            exports.record_enum_members(
                class_id,
                crate::metadata::id_signature::enum_class_member_signatures(
                    container,
                    class.has_enum_entries,
                )
                .map_err(|error| format!("{name}: {error}"))?,
            );
        }
        let origins = record.function_origins_in_metadata_order();
        for (declaration, origin) in class.functions.iter().zip(&origins) {
            let private = declaration.visibility == crate::types::Visibility::Private;
            // A private member is declared and called by this file's own IR alone: no other
            // module names it, so it is signed for the file's bodies but never exported.
            if private && !matches!(origin, FunctionOrigin::Declared(_)) {
                continue;
            }
            let function = match origin {
                FunctionOrigin::Declared(callable) => ir
                    .checked_callable_functions
                    .get(callable)
                    .copied()
                    .ok_or_else(|| {
                        format!(
                            "class function {} has no IR body identity",
                            declaration.name
                        )
                    })?,
                // The forwarder common lowering generates for an `interface by` delegate is a
                // declaration of the class like any other: the metadata publishes it, and its
                // body is code this module emits for a caller in another module to reach.
                FunctionOrigin::Delegation(function) => *function,
                // The `equals`, `hashCode` and `toString` common lowering generates are
                // declarations of the class like any other: the metadata publishes them.
                FunctionOrigin::DataMember(role) => ir
                    .data_class_member(source.fq_name_id(), *role)
                    .ok_or_else(|| {
                        format!(
                            "generated class function {} has no IR body identity",
                            declaration.name
                        )
                    })?,
                FunctionOrigin::ValueClassAny(member) => ir
                    .data_class_member(
                        source.fq_name_id(),
                        match member {
                            crate::ir::IrValueClassAnyMember::Equals => {
                                crate::ir::IrDataClassMemberRole::Equals
                            }
                            crate::ir::IrValueClassAnyMember::HashCode => {
                                crate::ir::IrDataClassMemberRole::HashCode
                            }
                            crate::ir::IrValueClassAnyMember::ToString => {
                                crate::ir::IrDataClassMemberRole::ToString
                            }
                        },
                    )
                    .ok_or_else(|| {
                        format!(
                            "generated class function {} has no IR body identity",
                            declaration.name
                        )
                    })?,
                _ => continue,
            };
            let signature = package_function_signature(container, declaration)
                .map_err(|error| format!("{name}.{}: {error}", declaration.name))?;
            let receiver = if declaration.is_static {
                None
            } else {
                let receiver = ir.functions[function as usize]
                    .dispatch_receiver
                    .ok_or_else(|| {
                        format!(
                            "class function {} has no dispatch receiver",
                            declaration.name
                        )
                    })?;
                if receiver != source.fq_name_id() {
                    return Err(format!(
                        "class function {} lost its declared receiver signature",
                        declaration.name
                    ));
                }
                Some(ir.declared_class_self_type(receiver).ok_or_else(|| {
                    format!(
                        "class function {} lost its declared receiver application",
                        declaration.name
                    )
                })?)
            };
            declarations.record(function, signature.clone(), receiver);
            // The current prepared writer can serialize a non-generic dispatch classifier exactly.
            // A generic owner also needs its class parameters remapped into the synthetic prepared
            // root; do not publish a raw receiver that would erase that declaration contract.
            if source.type_params.is_empty()
                && source.captured_type_params.is_empty()
                && declaration.is_inline
                && !declaration.is_static
            {
                let dispatch = crate::types::Ty::obj_name(source.fq_name_id());
                if let Some(prepared) = super::prepared_inline::prepared_signature(
                    ir,
                    package,
                    function,
                    Some(dispatch),
                    declaration.vararg,
                ) {
                    let prepared = prepared
                        .map_err(|error| format!("{name}.{}: {error}", declaration.name))?;
                    declarations.record_prepared(function, prepared);
                }
            }
            if private {
                continue;
            }
            if !declaration.is_static {
                let identity = crate::libraries::KlibDependencyCallable {
                    module: module_name.to_owned(),
                    declaration: crate::libraries::KlibDeclarationSignature::Public(
                        signature.clone(),
                    ),
                };
                if source.is_interface {
                    exports.record_interface_member(function, identity);
                } else {
                    exports.record_member_declaration(function, identity);
                }
            }
            if !crate::backend::has_standalone_dependency_code(ir, function) {
                // A declaration without code has no callable to export, but a call leaving its
                // defaults out still reaches the entry that evaluates them.
                if ir.functions[function as usize].body.is_none()
                    && crate::backend::default_arguments::publishes_entry(ir, function)
                {
                    exports.record_entry_only_callable(
                        function,
                        crate::libraries::KlibDependencyCallable {
                            module: module_name.to_owned(),
                            declaration: crate::libraries::KlibDeclarationSignature::Public(
                                signature,
                            ),
                        },
                    );
                    if let Some(receiver) = receiver {
                        exports.record_member_receiver(function, receiver);
                    }
                }
                continue;
            }
            exports.record_callable(
                function,
                crate::libraries::KlibDependencyCallable {
                    module: module_name.to_owned(),
                    declaration: crate::libraries::KlibDeclarationSignature::Public(signature),
                },
            );
            if let Some(receiver) = receiver {
                exports.record_member_receiver(function, receiver);
            }
        }
        record_constructor_exports(ir, module_name, source, (record, class), container, exports)?;
        record_class_property_exports(
            ir,
            module_name,
            source,
            (record, class),
            container,
            exports,
        )?;
        record_private_property_accessors(ir, source, (record, class), container, declarations)?;
    }
    Ok(())
}

/// Record the identity of every constructor of `source` another module may call, an object
/// declaration another module may read as a value, and an enum class another module may read a
/// constant of.
///
/// The decoded class lists the primary constructor first when the record publishes one, then the
/// published secondary constructors in record order; `secondary_ordinals` joins each back to its
/// IR declaration. Only an ordinary class whose object this file lays out is constructible from
/// another module through an entry: an annotation is instantiated from its declaration instead,
/// and publishes no constructor. A generic class's entry takes its constructor's declared
/// parameter types, which a KLIB target realizes as it realizes the class's own storage; an inner
/// class's entry takes its enclosing instance first, as its constructor does, and realizes the
/// enclosing class's type parameters it captures the same way. Abstract and sealed classes
/// retain initializer declarations for checked superclass delegation, without allocation exports.
fn record_constructor_exports(
    ir: &IrFile,
    module_name: &str,
    source: &IrClass,
    (record, class): (
        &crate::metadata::class_declarations::ClassDeclarationRecord,
        &crate::metadata::semantic::KotlinClass,
    ),
    container: MetadataContainer<'_>,
    exports: &mut DependencyExportSignatures,
) -> Result<(), String> {
    let declarations = usize::from(record.emit_primary_ctor) + record.secondary_ordinals.len();
    if class.constructors.len() != declarations {
        return Err(format!(
            "class {} changed constructor declaration order ({} decoded, {declarations} recorded)",
            source.fq_name(),
            class.constructors.len(),
        ));
    }
    if source.is_interface || source.is_object || source.is_companion {
        return Ok(());
    }
    let primary = record
        .emit_primary_ctor
        .then_some(None)
        .filter(|_| source.has_primary_ctor);
    let secondaries = record
        .secondary_ordinals
        .iter()
        .map(|&ordinal| Some(ordinal));
    let skipped = usize::from(record.emit_primary_ctor && !source.has_primary_ctor);
    for (declaration, secondary) in class
        .constructors
        .iter()
        .skip(skipped)
        .zip(primary.into_iter().chain(secondaries))
    {
        // An enum's private constructor is a declaration its own constants call.
        if declaration.visibility == crate::types::Visibility::Private && !source.is_enum {
            continue;
        }
        let signature = constructor_signature(container, declaration)
            .map_err(|error| format!("{}.<init>: {error}", source.fq_name()))?;
        let class = ir
            .class_id_by_name(source.fq_name_id())
            .ok_or_else(|| format!("class {} has no IR identity", source.fq_name()))?;
        let constructor = crate::backend::ExportedConstructor { class, secondary };
        let identity = crate::libraries::KlibDependencyCallable {
            module: module_name.to_owned(),
            declaration: crate::libraries::KlibDeclarationSignature::Public(signature),
        };
        // An enum's constructor creates only its own constants, so it is a declaration only.
        if source.is_abstract || source.is_sealed || source.is_enum {
            exports
                .record_constructor_declaration(constructor, identity)
                .map_err(str::to_owned)?;
        } else {
            exports.record_constructor(constructor, identity);
        }
    }
    Ok(())
}

/// Join each published property accessor to its checked declaration. Source-written bodies retain
/// their exact function identities; concrete default accessors get target-neutral entry plans.
fn record_class_property_exports(
    ir: &IrFile,
    module_name: &str,
    source: &IrClass,
    (record, class): (
        &crate::metadata::class_declarations::ClassDeclarationRecord,
        &crate::metadata::semantic::KotlinClass,
    ),
    container: MetadataContainer<'_>,
    exports: &mut DependencyExportSignatures,
) -> Result<(), String> {
    let name = source.fq_name_id();
    if class.properties.len() != record.prop_origins.len() {
        let kind = if source.is_interface {
            "interface"
        } else {
            "class"
        };
        return Err(format!(
            "{kind} {} changed property declaration order ({} decoded, {} recorded)",
            source.fq_name(),
            class.properties.len(),
            record.prop_origins.len(),
        ));
    }
    let extensions = ir.member_ext_props.get(&name);
    for (declaration, origin) in class.properties.iter().zip(&record.prop_origins) {
        if declaration.visibility == crate::types::Visibility::Private {
            continue;
        }
        let mut selected =
            ir.local_property_layouts
                .iter()
                .filter_map(|(property, layout)| match (origin, layout) {
                    (
                        PropertyOrigin::Declared(index),
                        crate::ir::IrLocalPropertyLayout::Member {
                            owner,
                            property: at,
                            getter,
                            setter,
                            backing_field,
                            ..
                        },
                    ) if *owner == name && *at as usize == *index => {
                        Some((Some(*property), *getter, *setter, backing_field.is_some()))
                    }
                    (
                        PropertyOrigin::MemberExtension(index),
                        crate::ir::IrLocalPropertyLayout::MemberExtension {
                            owner,
                            getter,
                            setter,
                            ..
                        },
                    ) if *owner == name
                        && extensions
                            .and_then(|extensions| extensions.get(*index))
                            .is_some_and(|extension| extension.getter == *getter) =>
                    {
                        Some((Some(*property), Some(*getter), *setter, false))
                    }
                    (
                        PropertyOrigin::CompanionBlock(index),
                        crate::ir::IrLocalPropertyLayout::TopLevelAccessor {
                            getter,
                            setter,
                            receiver: None,
                            context_parameters,
                            delegate,
                        },
                    ) if context_parameters.is_empty()
                        && ir
                            .companion_blocks
                            .properties_of(name)
                            .nth(*index)
                            .is_some_and(|property| {
                                property.getter == Some(*getter)
                                    && property.setter == *setter
                                    && property.storage == *delegate
                            }) =>
                    {
                        Some((Some(*property), Some(*getter), *setter, false))
                    }
                    (
                        PropertyOrigin::CompanionBlock(index),
                        crate::ir::IrLocalPropertyLayout::TopLevelStorage {
                            storage,
                            getter,
                            setter,
                            qualifier: None,
                        },
                    ) if ir
                        .companion_blocks
                        .properties_of(name)
                        .nth(*index)
                        .is_some_and(|property| {
                            property.storage == Some(*storage)
                                && property.getter == *getter
                                && property.setter == *setter
                        }) =>
                    {
                        Some((Some(*property), *getter, *setter, true))
                    }
                    _ => None,
                });
        let first = selected.next();
        if selected.next().is_some() {
            return Err(format!(
                "{}.{} has ambiguous checked property declaration identities",
                source.fq_name(),
                declaration.name,
            ));
        }
        let (property, getter, setter, storage) = if let Some(first) = first {
            first
        } else {
            // Generated forwarders and metadata-only declarations need not have a FIR property.
            // The metadata origin still owns the exact IR declaration and its accessor body IDs.
            let (getter, setter, source_order) = match origin {
                PropertyOrigin::Declared(index) => {
                    let property = source.properties.get(*index).ok_or_else(|| {
                        format!(
                            "{}.{} has no recorded IR property declaration",
                            source.fq_name(),
                            declaration.name
                        )
                    })?;
                    (property.getter, property.setter, property.source_order)
                }
                PropertyOrigin::MemberExtension(index) => {
                    let property = extensions
                        .and_then(|properties| properties.get(*index))
                        .ok_or_else(|| {
                            format!(
                                "{}.{} has no recorded IR extension declaration",
                                source.fq_name(),
                                declaration.name
                            )
                        })?;
                    (
                        Some(property.getter),
                        property.setter,
                        property.source_order,
                    )
                }
                PropertyOrigin::Constant(_) => continue,
                PropertyOrigin::CompanionBlock(_) => {
                    return Err(format!(
                        "{}.{} has no exact checked companion-block accessor layout",
                        source.fq_name(),
                        declaration.name,
                    ));
                }
            };
            let owner = ir
                .class_id_by_name(name)
                .ok_or_else(|| format!("class {} has no IR identity", source.fq_name()))?;
            if ir.checked_properties.values().any(|property| {
                property.class == Some(owner) && property.source_order == source_order
            }) {
                return Err(format!(
                    "{}.{} lost its checked property layout",
                    source.fq_name(),
                    declaration.name
                ));
            }
            (None, getter, setter, false)
        };
        // A block property's accessors are receiver-less statics even when an interface declares
        // it, so the interface's rules for member accessors do not apply to it.
        let block_property = matches!(origin, PropertyOrigin::CompanionBlock(_));
        let accessor = |accessor| {
            package_property_accessor_signature(container, declaration, accessor)
                .map(|signature| crate::libraries::KlibDependencyCallable {
                    module: module_name.to_owned(),
                    declaration: crate::libraries::KlibDeclarationSignature::Accessor(signature),
                })
                .map_err(|error| format!("{}.{}: {error}", source.fq_name(), declaration.name))
        };
        if let Some(property) = property {
            exports.record_property_declaration(property, accessor(MetadataAccessor::Getter)?);
            if source.is_interface {
                exports.record_interface_property(property, accessor(MetadataAccessor::Getter)?);
            }
        }
        for (function, role, modifiers, present) in [
            (
                getter,
                MetadataAccessor::Getter,
                &declaration.getter_modifiers,
                true,
            ),
            (
                setter,
                MetadataAccessor::Setter,
                &declaration.setter_modifiers,
                declaration.is_var,
            ),
        ] {
            if !present || modifiers.visibility == crate::types::Visibility::Private {
                continue;
            }
            if let Some(function) = function {
                if crate::backend::has_standalone_dependency_code(ir, function) {
                    let receiver = match ir.functions[function as usize].dispatch_receiver {
                        Some(owner) => {
                            if owner != name {
                                return Err(format!(
                                    "{}.{} lost its accessor receiver identity",
                                    source.fq_name(),
                                    declaration.name
                                ));
                            }
                            Some(ir.declared_class_self_type(owner).ok_or_else(|| {
                                format!(
                                    "class {} has no declared accessor receiver application",
                                    source.fq_name()
                                )
                            })?)
                        }
                        None => None,
                    };
                    exports.record_callable(function, accessor(role)?);
                    if let Some(receiver) = receiver {
                        exports.record_member_receiver(function, receiver);
                    }
                }
            } else if (!source.is_interface || block_property)
                && modifiers.is_default
                && !modifiers.modality.is_abstract()
                && !modifiers.is_external
                && !declaration.is_external
                && !declaration.is_expect
            {
                // Without a checked storage operation this is an honest metadata-only export;
                // do not invent a property ID or infer a field access from an accessor spelling.
                let Some(property) = property else { continue };
                if !storage || !ir.checked_properties.contains_key(&property) {
                    return Err(format!(
                        "{}.{} has no checked storage for its default accessor",
                        source.fq_name(),
                        declaration.name
                    ));
                }
                let operation = match role {
                    MetadataAccessor::Getter => {
                        crate::backend::ExportedPropertyAccessor::Getter(property)
                    }
                    MetadataAccessor::Setter => {
                        crate::backend::ExportedPropertyAccessor::Setter(property)
                    }
                };
                exports.record_property_accessor(operation, accessor(role)?);
            } else if property.is_some()
                && (!source.is_interface || block_property)
                && !modifiers.modality.is_abstract()
                && !modifiers.is_external
                && !declaration.is_external
                && !declaration.is_expect
            {
                return Err(format!(
                    "{}.{} has no checked body for its declared accessor",
                    source.fq_name(),
                    declaration.name,
                ));
            }
        }
    }
    Ok(())
}

/// Sign the default accessors of `source`'s private member properties with backing fields. No
/// other module names them, so they are not exported; this file's IR declares and calls them.
fn record_private_property_accessors(
    ir: &IrFile,
    source: &IrClass,
    (record, class): (
        &crate::metadata::class_declarations::ClassDeclarationRecord,
        &crate::metadata::semantic::KotlinClass,
    ),
    container: MetadataContainer<'_>,
    declarations: &mut super::inline_ir::DeclarationSignatures,
) -> Result<(), String> {
    let name = source.fq_name_id();
    for (declaration, origin) in class.properties.iter().zip(&record.prop_origins) {
        if declaration.visibility != crate::types::Visibility::Private {
            continue;
        }
        let PropertyOrigin::Declared(index) = origin else {
            continue;
        };
        let mut selected = ir
            .local_property_layouts
            .iter()
            .filter_map(|(property, layout)| match layout {
                crate::ir::IrLocalPropertyLayout::Member {
                    owner,
                    property: at,
                    getter,
                    setter,
                    backing_field: Some(_),
                    ..
                } if *owner == name && *at as usize == *index => {
                    Some((*property, *getter, *setter))
                }
                _ => None,
            });
        let (Some((property, getter, setter)), None) = (selected.next(), selected.next()) else {
            continue;
        };
        for (written, role, present, operation) in [
            (
                getter,
                MetadataAccessor::Getter,
                true,
                crate::backend::ExportedPropertyAccessor::Getter(property),
            ),
            (
                setter,
                MetadataAccessor::Setter,
                declaration.is_var,
                crate::backend::ExportedPropertyAccessor::Setter(property),
            ),
        ] {
            if !present || written.is_some() {
                continue;
            }
            let signature = package_property_accessor_signature(container, declaration, role)
                .map_err(|error| format!("{}.{}: {error}", source.fq_name(), declaration.name))?;
            declarations.record_private_accessor(operation, signature);
        }
    }
    Ok(())
}

/// The metadata classifier scopes around `name`, outermost first and including `name`.
fn metadata_class_chain<'a>(
    package: &[String],
    name: &'a str,
    classes: &'a crate::fx_hash::HashMap<String, crate::metadata::semantic::KotlinClass>,
) -> Result<Option<Vec<MetadataClass<'a>>>, String> {
    let prefix = if package.is_empty() {
        String::new()
    } else {
        format!("{}/", package.join("/"))
    };
    let local = name
        .strip_prefix(&prefix)
        .ok_or_else(|| format!("class {name} lies outside its package"))?;
    let segments = local.split('.').collect::<Vec<_>>();
    let mut chain = Vec::with_capacity(segments.len());
    for depth in 0..segments.len() {
        let key = format!("{prefix}{}", segments[..=depth].join("."));
        let class = classes
            .get(&key)
            .ok_or_else(|| format!("enclosing class {key} is absent from its fragment"))?;
        if class.visibility == crate::types::Visibility::Private {
            return Ok(None);
        }
        chain.push(MetadataClass::of(segments[depth], class));
    }
    Ok(Some(chain))
}

/// The common-IR function of a property's source-declared setter, whose parameter name the
/// declaration record keeps.
fn declared_setter(
    ir: &crate::ir::IrFile,
    declaration: &crate::ir::IrPackageProperty,
) -> Option<u32> {
    match ir.local_property_layouts.get(&declaration.property)? {
        crate::ir::IrLocalPropertyLayout::TopLevelStorage { setter, .. }
        | crate::ir::IrLocalPropertyLayout::TopLevelAccessor { setter, .. } => *setter,
        _ => None,
    }
}

/// The classes a library records for a file, in fragment order: each top-level source classifier
/// in declaration order, each followed by the classifiers its `nestedClassName` list names (the
/// declared ones, those a compiler plugin generated, the companion), in that list's order. A
/// classifier declared in executable code is no declaration of the library.
fn library_classes(ir: &IrFile) -> Result<Vec<&IrClass>, crate::metadata::class_id::ClassIdError> {
    for class in &ir.classes {
        if class.is_source_declared
            && class.enclosure.is_none()
            && !class.is_enum_entry
            && !crate::metadata::local_classifiers::is_local(ir, class)
            && class.declaration_name.is_none()
        {
            return Err(crate::metadata::class_id::ClassIdError::UnknownName(
                crate::libraries::ClassifierDeclarationKey::Ordinary(class.fq_name_id()),
            ));
        }
    }
    let mut top_level = ir
        .classes
        .iter()
        .enumerate()
        .filter(|(_, class)| {
            class.is_source_declared
                && class.enclosure.is_none()
                && !class.is_local_class
                && !class.is_anonymous_object
                && !class.is_enum_entry
                && matches!(
                    class.declaration_name.as_ref(),
                    Some(crate::types::ClassifierDeclarationName::TopLevel { .. })
                )
        })
        .map(|(index, class)| {
            let order = ir
                .class_source_order(index as crate::ir::ClassId)
                .expect("a source classifier carries its stable declaration order");
            (order, class)
        })
        .collect::<Vec<_>>();
    top_level.sort_by_key(|(order, _)| *order);
    let mut ordered = Vec::with_capacity(ir.classes.len());
    let mut pending = top_level
        .into_iter()
        .rev()
        .map(|(_, class)| class)
        .collect::<Vec<_>>();
    let nested = crate::metadata::class_declarations::NestedClassifierInventory::new(ir);
    while let Some(class) = pending.pop() {
        ordered.push(class);
        pending.extend(nested.names(class).into_iter().rev().map(|segment| {
            let id = ir
                .class_id_by_name(class.fq_name.nested_child(segment))
                .expect("a listed nested classifier is declared in its owner's file");
            &ir.classes[id as usize]
        }));
    }
    Ok(ordered)
}

/// A construct of `class` this writer does not record yet.
fn unsupported_class_construct(ir: &IrFile, class: &IrClass) -> Option<&'static str> {
    if ir
        .companion_blocks
        .properties_of(class.fq_name_id())
        .any(|property| !companion_accessor_bodies(ir, property))
    {
        return Some("companion blocks");
    }
    None
}

/// Block properties the writer can publish: an accessor-only property, whose accessors are
/// receiver-less functions with bodies, or a stored one, whose declared accessors are the same and
/// whose default accessors are exported as operations on its checked storage, or a delegated one,
/// whose storage is its `$delegate` and whose accessors are declared functions with bodies. The
/// defining module initializes the owning class around each access.
fn companion_accessor_bodies(ir: &IrFile, property: &crate::ir::IrCompanionBlockProperty) -> bool {
    let declared_accessors_have_bodies = || {
        property
            .getter
            .into_iter()
            .chain(property.setter)
            .all(|function| {
                let function = &ir.functions[function as usize];
                function.dispatch_receiver.is_none() && function.body.is_some()
            })
    };
    match property.storage {
        None => {
            property.getter.is_some()
                && (!property.is_var || property.setter.is_some())
                && declared_accessors_have_bodies()
        }
        Some(_) => declared_accessors_have_bodies(),
    }
}

/// The value a class `const val`'s static storage is initialized with.
fn static_constant(ir: &IrFile, storage: u32) -> Option<crate::ir::IrConst> {
    let init = ir.statics.get(storage as usize)?.init?;
    match &ir.exprs[init as usize] {
        crate::ir::IrExpr::Const(constant) => Some(constant.clone()),
        _ => None,
    }
}

/// A `const val`'s value: the constant its storage is initialized with.
fn constant_value(
    ir: &crate::ir::IrFile,
    declaration: &crate::ir::IrPackageProperty,
) -> Option<crate::ir::IrConst> {
    if !declaration.is_const {
        return None;
    }
    let crate::ir::IrLocalPropertyLayout::TopLevelStorage { storage, .. } =
        ir.local_property_layouts.get(&declaration.property)?
    else {
        return None;
    };
    static_constant(ir, *storage)
}

#[cfg(test)]
mod target_binding_tests {
    use super::*;
    use crate::native_target::{Arch, NativeTarget, Os};

    fn stamp() -> KlibStamp {
        KlibStamp::new(
            crate::kotlin_version::KotlinVersion::V2_4_21,
            crate::language_version::LanguageVersion::V2_4,
        )
    }

    fn manifest(backend: &KlibBackend) -> String {
        let entries = backend.finish(KlibModule::default(), "probe");
        let bytes = entries
            .iter()
            .find_map(|(path, bytes)| (path == "default/manifest").then_some(bytes))
            .expect("a KLIB backend writes its manifest");
        String::from_utf8(bytes.clone()).expect("the manifest is UTF-8")
    }

    #[test]
    fn native_metadata_output_stays_target_neutral_until_explicitly_bound() {
        let neutral = KlibBackend::new(KlibPlatform::Native, stamp());
        assert_eq!(
            manifest(&neutral),
            "abi_version=2.4.0\n\
             builtins_platform=NATIVE\n\
             compiler_version=2.4.21\n\
             ir_signature_versions=1,2\n\
             metadata_version=2.4.0\n\
             native_targets=\n\
             unique_name=probe\n"
        );

        let target = NativeTarget::new(Arch::X86_64, Os::Linux);
        let targeted = KlibBackend::new(KlibPlatform::Native, stamp())
            .with_native_target(target)
            .expect("linux-x86_64 has a Kotlin/Native identity");
        assert_eq!(
            manifest(&targeted),
            "abi_version=2.4.0\n\
             builtins_platform=NATIVE\n\
             compiler_version=2.4.21\n\
             ir_signature_versions=1,2\n\
             metadata_version=2.4.0\n\
             native_targets=linux_x64\n\
             unique_name=probe\n"
        );
    }

    #[test]
    fn native_target_binding_rejects_the_wrong_platform_and_unmapped_target() {
        let x64 = NativeTarget::new(Arch::X86_64, Os::Linux);
        assert!(matches!(
            KlibBackend::new(KlibPlatform::WasmJs, stamp()).with_native_target(x64),
            Err(KlibTargetBindingError::NonNativePlatform(
                KlibPlatform::WasmJs
            ))
        ));

        let riscv = NativeTarget::new(Arch::Riscv64, Os::Linux);
        assert!(matches!(
            KlibBackend::new(KlibPlatform::Native, stamp()).with_native_target(riscv),
            Err(KlibTargetBindingError::UnsupportedNativeTarget(target)) if target == riscv
        ));
    }
}
