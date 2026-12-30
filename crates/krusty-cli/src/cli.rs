//! kotlinc-compatible command line, so `krusty` can stand in for `kotlinc` in a build. The command
//! line is split by kotlinc's own rules and argument table ([`crate::kotlinc_arguments`]); this
//! module applies the arguments krusty implements and accepts source files **or directories**. A
//! kotlinc argument krusty does not implement is a fatal error: the same command line must never
//! compile successfully into something other than what it asks kotlinc for.

use std::path::PathBuf;
use std::sync::Arc;

use krusty::features::CompilationTarget;
use krusty::jvm::classpath::Classpath;
use krusty::jvm::compilation_inputs::{JdkApi, JdkReleaseError, JvmCompilationInputInventory};
use krusty::kotlin_version::KotlinVersion;
use krusty::language_settings::LanguageSettings;
use krusty::language_version::LanguageVersion;
use krusty::plugins::cli::PluginConfig;
pub use krusty::plugins::command_line::PluginResolution;
use krusty_jvm::ir_emit::{JvmDefaultMode, LambdaModes, StringConcatMode, WhenExpressionMode};
use krusty_jvm::JvmBackend;

use crate::kotlinc_arguments::{self, Catalog, Disposition, Lifecycle, Origin, ValueKind};

mod arguments;
mod fragment_libraries;
mod fragments;
mod language_features;
mod source_roots;
mod warning_policy;

pub use arguments::CLASSPATH_SEPARATOR;
use arguments::{
    apply, finish_jvm_target, finish_language_settings, finish_warning_policy, take_quirk_fixes,
    take_reference_version, unsupported, ParsedSettings,
};
pub use source_roots::diagnostic_path;
use source_roots::{duplicate_source_root, SourceRoots};
pub use warning_policy::{WarningDisposition, WarningLevel, WarningPolicy};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CliWarning {
    /// kotlinc's diagnostic name, printed under `-Xrender-internal-diagnostic-names`.
    pub name: Option<krusty::diag::DiagnosticName>,
    /// Whether `-Xwarning-level` addresses the warning by its name.
    pub leveled: bool,
    /// kotlinc's message before rendering ([`krusty::diag::render_message`]).
    pub message: String,
}

impl CliWarning {
    /// The name `-Xwarning-level` addresses, if any.
    pub fn level_name(&self) -> Option<krusty::diag::DiagnosticName> {
        self.name.filter(|_| self.leveled)
    }
}

/// A problem kotlinc reports while reading its arguments, after the syntax warnings: a
/// `-XXLanguage` value it cannot use. An error fails the invocation once everything is reported.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArgumentProblem {
    pub is_error: bool,
    /// kotlinc's message before rendering ([`kotlinc_arguments::render`]).
    pub message: String,
}

impl ArgumentProblem {
    fn warning(message: String) -> Self {
        Self {
            is_error: false,
            message,
        }
    }

    fn error(message: String) -> Self {
        Self {
            is_error: true,
            message,
        }
    }
}

pub struct Options {
    /// The platform whose rules the language arguments were read under: a language feature only
    /// other platforms consult is inert for it.
    pub compilation_target: CompilationTarget,
    /// Output directory or `.jar` (kotlinc `-d`).
    pub dest: PathBuf,
    /// Classpath entries (dirs/jars).
    pub classpath: Vec<PathBuf>,
    /// Classpath entries whose Kotlin `internal` declarations are visible to this module.
    pub friend_paths: Vec<PathBuf>,
    /// Friend paths for sources checked in a separate common fragment. An empty scope must
    /// still be recorded so it does not inherit the platform fragment's friends.
    pub source_friend_paths: std::collections::HashMap<String, Vec<PathBuf>>,
    /// Batch-compilable Kotlin and Java source inputs (directories already expanded). Java files
    /// contribute source headers to Kotlin analysis; their executable bodies remain javac's work.
    pub sources: Vec<String>,
    /// The `sources` a multiplatform fragment other than the platform leaf lists: common sources
    /// folded into the leaf's compilation (`-Xfragment-refines`).
    pub common_sources: Vec<String>,
    /// Each source a multiplatform fragment lists, with that fragment, which bounds the
    /// declarations the source sees.
    pub source_fragments: std::collections::HashMap<String, krusty::source::SourceFragment>,
    /// Module name → `<module>.kotlin_module` (kotlinc `-module-name`, default `main`).
    pub module_name: String,
    /// Standard per-compilation language/API versions and their finalized feature baseline.
    pub language_settings: LanguageSettings,
    /// Arguments krusty skips, each reported once.
    pub ignored: Vec<String>,
    /// kotlinc's own command-line syntax errors (`Invalid argument: -foo`), in its words. Any one
    /// stops the invocation before compiling, exactly as kotlinc does.
    pub argument_errors: Vec<String>,
    /// kotlinc's command-line syntax warnings (an unknown `-X` flag, a deprecated spelling, an
    /// unreadable argfile), in its words; compilation is unchanged.
    pub argument_warnings: Vec<String>,
    /// Advanced options absent from the selected kotlinc release. The normal CLI follows kotlinc
    /// and only warns; the persistent worker refuses them because its build action cannot safely
    /// assume an unknown option is output-neutral.
    pub(crate) unknown_extra_flags: Vec<String>,
    /// What kotlinc reports about the `-XXLanguage` arguments after the syntax warnings: the
    /// unsafe-arguments notice and each value it cannot use.
    pub language_feature_problems: Vec<ArgumentProblem>,
    /// kotlinc's configuration errors (a feature that cannot be disabled), in its words. They are
    /// reported before the configuration warnings and fail the invocation.
    pub configuration_errors: Vec<String>,
    /// A declared language or API level the reference rejects after configuration diagnostics.
    pub retired_version_error: Option<String>,
    /// kotlinc's `info:` lines about the libraries a common fragment is compiled against, in its
    /// words.
    pub fragment_library_notes: Vec<String>,
    /// The libraries a native compilation's common fragments name with `-Xfragment-dependency` and
    /// `-Xfragment-friend-dependency` when it compiles one session per fragment
    /// (`-Xseparate-kmp-compilation` and `-Xmulti-platform`), as written; read only by
    /// [`parse_native`]. The JVM compiler selects fragment roots from its existing classpath.
    pub separate_fragment_libraries: Vec<PathBuf>,
    /// Named CLI warnings and their configured severity. These are evaluated before compilation;
    /// an `error` level fails the invocation and `disabled` removes the diagnostic entirely.
    pub warning_policy: WarningPolicy,
    pub warnings: Vec<CliWarning>,
    /// `-Xrender-internal-diagnostic-names`: print each named diagnostic as `[NAME] message`.
    pub diagnostic_names: krusty::diag::DiagnosticNames,
    /// Invalid or explicitly requested-but-unemittable options. The driver reports these and exits
    /// before compilation rather than silently producing a different artifact.
    pub errors: Vec<String>,
    /// The entries of `errors` that are krusty's limits rather than the command line's: a kotlinc
    /// argument, output shape, fragment layout or language feature that kotlinc compiles and
    /// krusty does not implement. A build tool leaves a compilation whose only errors are these to
    /// kotlinc.
    pub refusals: Vec<String>,
    /// `-version` / `-help` requested (handled before compiling).
    pub print_version: bool,
    pub print_help: bool,
    /// `-jdk-home <dir>`: the JDK whose bootclasspath (`lib/modules` on JDK 9+, `jre/lib/rt.jar`
    /// on JDK 8) seeds the compile classpath.
    pub jdk_home: Option<PathBuf>,
    /// `-no-stdlib`: do not add the Kotlin standard library to the compile classpath.
    pub no_stdlib: bool,
    /// `-no-reflect`: do not add Kotlin reflection to the compile classpath.
    pub no_reflect: bool,
    /// `-no-jdk`: do NOT add the platform JDK to the classpath (kotlinc semantics).
    pub no_jdk: bool,
    /// `-jvm-default <mode>` (or legacy `-Xjvm-default <mode>`): how an interface's members with
    /// bodies are realized on the JVM.
    pub jvm_default: JvmDefaultMode,
    /// A `-jvm-default` / `-Xjvm-default` argument chose [`Self::jvm_default`], rather than
    /// kotlinc's own default leaving it. An explicit mode decides whether the frontend sees the
    /// JVM-default language feature, as it does in kotlinc.
    pub jvm_default_explicit: bool,
    /// `-java-parameters`: write a `MethodParameters` attribute naming each declared parameter, so a
    /// reflection-driven framework can read the names without a debug table.
    pub java_parameters: bool,
    /// Independently selected `-Xlambdas` / `-Xsam-conversions` strategies.
    pub lambda_modes: LambdaModes,
    /// `-Xno-param-assertions`: omit the `Intrinsics.checkNotNullParameter` guards kotlinc emits at
    /// the entry of every function reachable from Java.
    pub no_param_assertions: bool,
    /// `-Xno-call-assertions`: omit the not-null assertions on platform-typed values coming back
    /// from Java. Recorded, but krusty emits no such assertions yet, so it changes no bytes today.
    pub no_call_assertions: bool,
    /// `-Xno-receiver-assertions`: omit those assertions where the platform value is the receiver
    /// of an extension call.
    pub no_receiver_assertions: bool,
    /// `-Xno-new-java-annotation-targets`: omit Java 8 `ElementType.TYPE_USE` and
    /// `ElementType.TYPE_PARAMETER` from synthesized `@java.lang.annotation.Target` mirrors.
    pub no_new_java_annotation_targets: bool,
    /// `-jvm-target <v>`: the emitted class-file major version (kotlinc maps `1.8`→52, `9`→53, …,
    /// `25`→69). `None` keeps krusty's default (Java 8 / major 52), which runs on the test JDK.
    pub jvm_target_major: Option<u16>,
    /// `-Xjvm-enable-preview`: every class file is marked as compiled with preview features (minor
    /// version 65535), which no release JVM loads, and from JVM target 28 carries the identity flag
    /// on its non-interface `InnerClasses` entries.
    pub jvm_enable_preview: bool,
    /// `-Xjdk-release=<v>`: the JDK release whose API the sources compile against. kotlinc also
    /// derives the JVM target from it. A release other than the selected JDK's own is read from
    /// that release's signatures in the JDK's `lib/ct.sym` (see [`Options::compilation_inputs`]).
    pub jdk_release: Option<u16>,
    /// `-Xbackend-threads=<n>`: how many threads the compilation spends on a module's files once
    /// their signatures are final. `None` is one per core the process may use, which is also what
    /// kotlinc's `0` asks for. The classes and diagnostics are the same for any number.
    pub worker_threads: Option<std::num::NonZeroUsize>,
    /// The compiler-plugin switches (`-Xplugin`, `-P`, `-Xcompiler-plugin`), resolved against krusty's
    /// extension registry by [`Options::resolve_plugins`].
    pub plugins: PluginConfig,
    /// `-Xkotlin-reference-version=<major.minor.patch>`: the supported kotlinc release whose output
    /// (diagnostic wording, class-file details) this compilation reproduces. `None` leaves the
    /// choice to `KRUSTY_LANGUAGE_VERSION`, then the newest supported release.
    pub kotlin_reference_version: Option<KotlinVersion>,
    /// Quirks selected by `-Xfix-kotlinc-defects`, `-Xjvm-platform-behavior` and
    /// `-Xkotlinc-native-runtime`.
    pub quirk_fixes: krusty::kotlin_version::QuirkFixes,
    /// `-Xkotlinc-compatible`, read after argument files are expanded: a Kotlin/Native compilation
    /// reproduces kotlinc-native instead of fixing its defects by default.
    pub kotlinc_compatible: bool,
    /// `-Xmetadata-version <major.minor>`: the artifact stamp written as every `@kotlin.Metadata`
    /// `mv` and as the `.kotlin_module` header version (`[X, Y, 0]`). This does not select language
    /// semantics. `None` keeps the default stamp, the implemented language version.
    pub metadata_version: Option<[i32; 3]>,
    /// `-Xexplicit-api=strict|warning|disable`: kotlinc's explicit API mode, applied to the
    /// language settings once they are built.
    pub explicit_api: Option<String>,
    /// `-Xreturn-value-checker=default|check|full|disable`: kotlinc's return value checker mode,
    /// applied to the language settings once they are built.
    pub return_value_checker: Option<String>,
    /// `-XXexplicit-return-types=strict|warning|disable`: only the return-type checks of explicit
    /// API mode.
    pub explicit_return_types: Option<String>,
    /// `-Xassertions=always-enable|always-disable|legacy`: the `assert(...)` mode, applied to the
    /// language settings once they are built.
    pub assertions: Option<String>,
    /// `-Xstring-concat`: how a string concatenation is built.
    pub string_concat: StringConcatMode,
    pub jsr305: krusty::jvm::jsr305::Jsr305Settings,
    pub when_expressions: WhenExpressionMode,
    /// `-Xuse-inline-scopes-numbers` (kotlinc's `USE_INLINE_SCOPES_NUMBERS` configuration): name
    /// inlined locals by their inline scope's number instead of `$iv` suffixes.
    pub inline_scopes_numbers: bool,
    /// Report IR actualization's diagnostics past frontend errors, as kotlinc's diagnostic test
    /// pipeline does. Not a command-line argument: kotlinc's command line never reaches IR
    /// actualization with a frontend error, so a test harness sets it.
    pub actualizes_past_frontend_errors: bool,
    /// `-opt-in=<fq name>[,<fq name>…]` (also `-opt-in <value>`, repeatable): requirement markers
    /// accepted module-wide, applied to the language settings once they are built.
    pub opt_in: Vec<String>,
    /// `-Xsuppress-version-warnings`: omit the deprecated and experimental language/API warnings.
    /// Redundant feature arguments stay reported.
    pub suppress_version_warnings: bool,
    /// `-Xreport-all-warnings`: a failed compilation reports its warnings beside its errors. Without
    /// it, kotlinc reports only the errors of a compilation that fails.
    pub report_all_warnings: bool,
    /// `-Xallow-no-source-files`: a command line with no sources compiles an empty module, writing
    /// only its `.kotlin_module`, instead of failing.
    pub allow_no_source_files: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            compilation_target: CompilationTarget::Jvm,
            dest: PathBuf::from("krusty-out"),
            classpath: Vec::new(),
            friend_paths: Vec::new(),
            source_friend_paths: std::collections::HashMap::new(),
            sources: Vec::new(),
            common_sources: Vec::new(),
            source_fragments: std::collections::HashMap::new(),
            module_name: "main".to_string(),
            // Parsing replaces this once it knows the selected release.
            language_settings: LanguageSettings::for_release(
                KotlinVersion::newest(),
                krusty::language_version::LanguageVersion::default(),
                None,
                &[],
            )
            .expect("the default language/API versions are compatible"),
            ignored: Vec::new(),
            argument_errors: Vec::new(),
            argument_warnings: Vec::new(),
            unknown_extra_flags: Vec::new(),
            language_feature_problems: Vec::new(),
            configuration_errors: Vec::new(),
            retired_version_error: None,
            fragment_library_notes: Vec::new(),
            separate_fragment_libraries: Vec::new(),
            warning_policy: WarningPolicy::default(),
            diagnostic_names: krusty::diag::DiagnosticNames::Hidden,
            warnings: Vec::new(),
            errors: Vec::new(),
            refusals: Vec::new(),
            print_version: false,
            print_help: false,
            jdk_home: None,
            no_stdlib: false,
            no_reflect: false,
            no_jdk: false,
            jvm_target_major: None,
            jvm_enable_preview: false,
            jdk_release: None,
            worker_threads: None,
            kotlin_reference_version: None,
            quirk_fixes: krusty::kotlin_version::QuirkFixes::NONE,
            kotlinc_compatible: false,
            metadata_version: None,
            jvm_default: JvmDefaultMode::default(),
            jvm_default_explicit: false,
            java_parameters: false,
            lambda_modes: LambdaModes::default(),
            no_param_assertions: false,
            no_call_assertions: false,
            no_receiver_assertions: false,
            no_new_java_annotation_targets: false,
            plugins: PluginConfig::default(),
            explicit_api: None,
            explicit_return_types: None,
            return_value_checker: None,
            assertions: None,
            string_concat: StringConcatMode::default(),
            jsr305: Default::default(),
            when_expressions: WhenExpressionMode::default(),
            inline_scopes_numbers: false,
            actualizes_past_frontend_errors: false,
            opt_in: Vec::new(),
            suppress_version_warnings: false,
            report_all_warnings: false,
            allow_no_source_files: false,
        }
    }
}

/// Map a kotlinc `-jvm-target` value to the class-file major version it produces under the
/// reference `release`, or to kotlinc's own error for a value it refuses.
pub fn jvm_target_to_major(v: &str, release: KotlinVersion) -> Result<u16, String> {
    krusty_jvm::jvm_target::class_major(v, release)
}

/// Parse argv (already skipping the program name) the way kotlinc does: `@file` argfiles expand
/// inline, the reference release's argument table decides what each token is, and krusty then
/// applies the arguments it implements.
pub fn parse(argv: impl IntoIterator<Item = String>) -> Options {
    read(argv, Reading::Compilation, CompilationTarget::Jvm)
}

/// [`parse`] for a Kotlin/Native compilation: the libraries a common fragment names are KLIBs the
/// native compiler reads, not a JVM classpath, so they are kept in
/// [`Options::separate_fragment_libraries`] instead of being loaded as one.
pub fn parse_native(argv: impl IntoIterator<Item = String>) -> Options {
    read(argv, Reading::NativeCompilation, CompilationTarget::Native)
}

/// The language settings a kotlinc command line selects, and the errors that make them unusable.
pub struct LanguageArguments {
    pub settings: LanguageSettings,
    /// In kotlinc's order: a refused or invalid language argument, a `-XXLanguage` value kotlinc
    /// rejects, then a configuration error (a feature that cannot be disabled).
    pub errors: Vec<String>,
}

/// The one construction of [`LanguageSettings`] from kotlinc arguments, shared by the command line,
/// the build worker and the language server: [`parse`]'s reading of every language argument, with
/// no source discovery and no plugin resolution. Arguments that do not concern the language are
/// read and otherwise ignored.
pub fn language_settings(argv: impl IntoIterator<Item = String>) -> LanguageArguments {
    let opts = read(argv, Reading::LanguageOnly, CompilationTarget::Jvm);
    let mut errors = opts.errors;
    errors.extend(
        opts.language_feature_problems
            .into_iter()
            .filter(|problem| problem.is_error)
            .map(|problem| problem.message),
    );
    errors.extend(opts.configuration_errors);
    errors.extend(opts.retired_version_error);
    LanguageArguments {
        settings: opts.language_settings,
        errors,
    }
}

/// How a language argument occupies a command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageArgument {
    /// The argument stands alone (`-progressive`, `-XXLanguage:+F`, `-Xcontext-parameters`).
    Alone,
    /// The argument's value is the next one (`-language-version 2.3`).
    WithValue,
}

/// The reference release a krusty command reproduces when its arguments name none: the one
/// [`krusty::kotlin_version::REFERENCE_VERSION_VARIABLE`] selects, or the newest supported one. Every
/// command-line driver (the compiler, `kotlinc-native`, `cinterop`, the language server) chooses
/// its release through this once, and an invalid environment is an error, never another release.
pub fn configured_reference() -> Result<KotlinVersion, String> {
    krusty::kotlin_version::configured_target()
}

/// Whether `argument` selects language settings in the reference release's argument table: the
/// language or API version, `-progressive`, `-XXLanguage`, or an `@Enables`/`@Disables`
/// argument. A caller that mixes its own options with kotlinc's uses this to hand exactly these to
/// [`language_settings`].
pub fn language_argument(reference: KotlinVersion, argument: &str) -> Option<LanguageArgument> {
    if argument.starts_with("-XXLanguage:") {
        return Some(LanguageArgument::Alone);
    }
    let catalog = Catalog::for_version(reference)
        .expect("every supported reference release has an argument table");
    let key = argument.split_once('=').map_or(argument, |(key, _)| key);
    let spec = catalog.by_name(key)?;
    let selects_language = matches!(
        spec.name.as_str(),
        "-language-version" | "-api-version" | "-progressive"
    ) || spec.changes_language_features();
    if !selects_language {
        return None;
    }
    Some(occupancy(spec, argument))
}

/// How `argument`, any argument of the reference release's table, occupies a command line: as
/// kotlinc's tokenizer reads it, an argument with a value that is not joined by `=` takes the
/// next one, and a boolean stands alone. `None` for an argument the table does not list.
pub fn argument_occupancy(reference: KotlinVersion, argument: &str) -> Option<LanguageArgument> {
    let catalog = Catalog::for_version(reference)
        .expect("every supported reference release has an argument table");
    let key = argument.split_once('=').map_or(argument, |(key, _)| key);
    Some(occupancy(catalog.by_name(key)?, argument))
}

fn occupancy(spec: &kotlinc_arguments::ArgumentSpec, argument: &str) -> LanguageArgument {
    let separate_value = spec.kind != ValueKind::Bool && !argument.contains('=');
    if separate_value {
        LanguageArgument::WithValue
    } else {
        LanguageArgument::Alone
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    Compilation,
    NativeCompilation,
    LanguageOnly,
}

fn read(
    argv: impl IntoIterator<Item = String>,
    reading: Reading,
    target: CompilationTarget,
) -> Options {
    let mut opts = Options {
        compilation_target: target,
        ..Options::default()
    };
    let mut argfile_problems = Vec::new();
    let expanded = kotlinc_arguments::argfile::expand(argv, &mut argfile_problems);
    let arguments = take_reference_version(expanded, &mut opts);
    let arguments = take_quirk_fixes(arguments, &mut opts);
    // An invalid environment is reported once, as a configuration error, by the driver that
    // chooses the compilation's release (`main`); the arguments are still read in a release's table.
    let reference_version = opts
        .kotlin_reference_version
        .unwrap_or_else(|| configured_reference().unwrap_or_else(|_| KotlinVersion::newest()));
    let catalog = Catalog::for_version(reference_version)
        .expect("every supported reference release has an argument table");
    let tokenized = kotlinc_arguments::tokenize(catalog, arguments, argfile_problems);
    opts.argument_errors = tokenized.errors();
    opts.argument_warnings = tokenized.warnings();
    opts.unknown_extra_flags = tokenized.unknown_extra_flags().to_vec();

    let mut parsed = ParsedSettings::default();
    for occurrence in &tokenized.occurrences {
        // kotlinc parses a removed argument only to warn that it has no effect.
        if occurrence.spec.origin == Origin::Removed {
            continue;
        }
        match kotlinc_arguments::disposition::of(&occurrence.spec.name) {
            Some(Disposition::Applied) => {
                apply(&mut opts, &mut parsed, occurrence, catalog.version)
            }
            Some(Disposition::Inert) => {}
            Some(Disposition::Unsupported) | None => {
                // A refused argument that changes language features is a language error too;
                // any other is the compilation's concern alone.
                if reading != Reading::LanguageOnly || occurrence.spec.changes_language_features() {
                    opts.refuse(unsupported(occurrence));
                }
            }
        }
    }
    if reading == Reading::LanguageOnly {
        finish_language_settings(
            &mut opts,
            parsed,
            catalog,
            &tokenized.explicit,
            Vec::new(),
            target,
        );
        return opts;
    }
    let fragments = fragments::check(&parsed.fragments, &tokenized.free);
    let mut duplicate_roots = Vec::new();
    let mut source_roots = SourceRoots::default();
    for source in &tokenized.free {
        let Some(collected) = source_roots.collect(source, &mut opts.sources) else {
            duplicate_roots.push(duplicate_source_root(source));
            continue;
        };
        if let Some(listed) = fragments
            .sources
            .iter()
            .find(|listed| listed.source == *source)
        {
            for collected_source in &collected {
                opts.source_fragments
                    .insert(collected_source.clone(), listed.fragment);
            }
            if listed.common {
                opts.common_sources.extend(collected);
            }
        }
    }
    if let Some(refusal) = fragments.unsupported {
        opts.refuse(refusal);
    }
    // kotlinc resolves source roots only once the module configuration is accepted, so a
    // configuration error ends the run before a duplicate root is reported.
    if !fragments.configuration_errors.is_empty() {
        duplicate_roots.clear();
    }
    opts.configuration_errors
        .extend(fragments.configuration_errors);
    if reading == Reading::NativeCompilation {
        opts.separate_fragment_libraries = fragments
            .libraries
            .iter()
            .map(|library| PathBuf::from(&library.path))
            .collect();
    } else {
        // Only a dependency that would actually be indexed can expose a hidden root to
        // another fragment. Resolve implicit inputs on demand for that check.
        let effective_classpath = std::cell::OnceCell::new();
        let libraries = fragment_libraries::load(
            &fragments.libraries,
            &fragments.common_sessions,
            reference_version,
            |dependency| {
                let paths = effective_classpath.get_or_init(|| {
                    opts.effective_classpath()
                        .unwrap_or_else(|_| opts.classpath.clone())
                });
                let physical = dependency.canonicalize().ok();
                paths.iter().any(|path| {
                    path == dependency
                        || physical
                            .as_ref()
                            .is_some_and(|root| path.canonicalize().ok().as_ref() == Some(root))
                })
            },
        );
        for source in &opts.sources {
            let Some(name) = opts
                .source_fragments
                .get(source)
                .and_then(|fragment| fragment.name())
            else {
                continue;
            };
            if fragments
                .common_sessions
                .iter()
                .any(|session| session.fragment == name)
            {
                opts.source_friend_paths.insert(
                    source.clone(),
                    libraries.friends.get(name).cloned().unwrap_or_default(),
                );
                if libraries.without_library_provider.contains(name) {
                    let fragment = opts
                        .source_fragments
                        .get_mut(source)
                        .expect("known source fragment");
                    *fragment = fragment.without_library_provider();
                }
            }
        }
        opts.fragment_library_notes = libraries.notes;
        for refusal in libraries.refusals {
            opts.refuse(refusal);
        }
    }
    opts.plugins.finish();
    opts.errors.append(&mut opts.plugins.errors);
    let lifecycle = kotlinc_arguments::lifecycle_warnings(&tokenized, reference_version)
        .into_iter()
        .map(|(lifecycle, message)| CliWarning {
            name: Some(match lifecycle {
                Lifecycle::Deprecated => krusty::diag::names::DEPRECATED_CLI_ARG,
                Lifecycle::Removed => krusty::diag::names::REMOVED_CLI_ARG,
            }),
            leveled: true,
            message,
        })
        .collect();
    finish_warning_policy(&mut opts, &parsed);
    finish_jvm_target(&mut opts, &parsed, reference_version);
    finish_language_settings(
        &mut opts,
        parsed,
        catalog,
        &tokenized.explicit,
        lifecycle,
        target,
    );
    // Kotlin 2.5 makes the existing switch a language feature. Either spelling enables the
    // same numbering, and an explicit switch stays on even if the feature is disabled manually.
    opts.inline_scopes_numbers |= opts
        .language_settings
        .features
        .has("JvmInlineScopesNumbers");
    if let Some(warning) = arguments::when_expressions_warning(&opts) {
        opts.warnings.push(warning);
    }
    // kotlinc reports a repeated source root after the configuration warnings.
    opts.warnings.append(&mut duplicate_roots);
    opts
}

impl Options {
    /// Whether kotlinc fails this command line too: some error is not one of krusty's own
    /// refusals. kotlinc exits with `COMPILATION_ERROR` (1) once its configuration reports any
    /// error, so such a command line exits 1 here too; one whose every error is a refusal exits 2.
    pub fn fails_kotlinc_too(&self) -> bool {
        self.retired_version_error.is_some()
            || self
                .errors
                .iter()
                .any(|error| !self.refusals.contains(error))
    }

    /// The exit status for a command line whose `errors` are reported: 1 where kotlinc fails it
    /// too, 2 where only krusty's own refusals remain.
    pub fn error_exit_status(&self) -> i32 {
        if self.fails_kotlinc_too() {
            1
        } else {
            2
        }
    }

    /// The exit status of a command line the driver refuses before compiling: a malformed
    /// argument ends with 1, any other reported error with [`Self::error_exit_status`].
    pub fn refusal_exit_status(&self) -> i32 {
        if self.argument_errors.is_empty() {
            self.error_exit_status()
        } else {
            1
        }
    }

    /// Report something kotlinc compiles that krusty does not implement.
    fn refuse(&mut self, refusal: String) {
        self.refusals.push(refusal.clone());
        self.errors.push(refusal);
    }

    /// Resolve the requested compiler plugins ([`krusty::plugins::command_line::resolve`]).
    pub fn resolve_plugins(&self, classpath: &[PathBuf]) -> PluginResolution {
        self.resolve_plugins_with(classpath, false)
    }

    /// Resolve the requested compiler plugins with krusty's out-of-process module-IR plugin host
    /// enabled ([`krusty::plugins::command_line::resolve_with_module_ir_host`]).
    pub fn resolve_plugins_with_module_ir_host(&self, classpath: &[PathBuf]) -> PluginResolution {
        self.resolve_plugins_with(classpath, true)
    }

    fn resolve_plugins_with(
        &self,
        classpath: &[PathBuf],
        module_ir_host: bool,
    ) -> PluginResolution {
        let classpath = classpath
            .iter()
            .map(|entry| entry.display().to_string())
            .collect::<Vec<_>>();
        let supported = KotlinVersion::supported()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        let reproduced_releases = supported.iter().map(String::as_str).collect::<Vec<_>>();
        if module_ir_host {
            krusty::plugins::command_line::resolve_with_module_ir_host(
                &self.plugins,
                &classpath,
                &self.module_name,
                &reproduced_releases,
            )
        } else {
            krusty::plugins::command_line::resolve(
                &self.plugins,
                &classpath,
                &self.module_name,
                &reproduced_releases,
            )
        }
    }
}

impl Options {
    /// The errors kotlinc reports for an `-Xjdk-release` whose API the selected JDK cannot provide
    /// (see [`JdkApi::for_release`]). Kept out of `parse` so parsing stays env-independent.
    pub fn check_jdk_release(&self) -> Result<(), Vec<JdkReleaseError>> {
        if self.no_jdk {
            return Ok(());
        }
        JdkApi::for_release(self.jdk_home.as_deref(), self.jdk_release).map(|_| ())
    }

    /// The classpath to drive resolution with: the user's `-cp` entries plus kotlinc's implicit
    /// standard library (with the script runtime beside it) and JDK modules, unless their
    /// corresponding `-no-*` option disables them.
    /// The ordinary argument-reading path leaves implicit toolchain resolution to compilation.
    pub fn effective_classpath(&self) -> Result<Vec<PathBuf>, String> {
        Ok(self.compilation_inputs()?.effective_classpath().to_vec())
    }

    /// [`Options::effective_classpath`] with the JDK API selection it made, which the classpath
    /// provider is built with.
    pub fn compilation_inputs(&self) -> Result<JvmCompilationInputInventory, String> {
        let mut cp = self.classpath.clone();
        if !self.no_stdlib {
            let stdlib = krusty::jvm::kotlin_stdlib_jar().ok_or_else(|| {
                "cannot locate kotlin-stdlib.jar; configure a Kotlin distribution or pass -no-stdlib"
                    .to_string()
            })?;
            if !cp.contains(&stdlib) {
                cp.push(stdlib);
            }
            // kotlinc puts its distribution's script runtime beside the standard library: it holds
            // the template a `.kts` script extends.
            if let Some(script_runtime) = krusty::jvm::kotlin_dist_jar("kotlin-script-runtime.jar")
            {
                if !cp.contains(&script_runtime) {
                    cp.push(script_runtime);
                }
            }
            if !self.no_reflect {
                let reflect = krusty::jvm::kotlin_dist_jar("kotlin-reflect.jar").ok_or_else(|| {
                    "cannot locate kotlin-reflect.jar in the selected Kotlin distribution; pass -no-reflect to disable it"
                        .to_string()
                })?;
                if !cp.contains(&reflect) {
                    cp.push(reflect);
                }
            }
        }
        // The JVM scripting compiler supplies its experimental default script template even
        // when -no-stdlib disables the legacy script runtime.
        let reference = self.language_settings.features.reference();
        if reference.has(krusty::kotlin_version::Quirk::ScriptUsesExperimentalTemplate)
            && self.sources.iter().any(|source| source.ends_with(".kts"))
        {
            if let Some(scripting) = krusty::jvm::kotlin_scripting_common_jar(reference.release())
                .filter(|scripting| !cp.contains(scripting))
            {
                cp.push(scripting);
            }
        }
        if self.no_jdk {
            return Ok(JvmCompilationInputInventory::from_effective_classpath(&cp));
        }
        let api =
            JdkApi::for_release(self.jdk_home.as_deref(), self.jdk_release).map_err(|errors| {
                errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            })?;
        Ok(JvmCompilationInputInventory::from_explicit_classpath_and_jdk_api(&cp, api))
    }

    /// The JVM backend this command line selects, emitting against `classpath`. The `krusty`
    /// executable and every in-process compile that runs under a parsed command line build their
    /// backend here, so the two cannot select different output shapes from the same arguments.
    pub fn jvm_backend(&self, classpath: Arc<Classpath>) -> JvmBackend {
        // The selected source-language level stamps `@kotlin.Metadata` and `.kotlin_module`, as
        // kotlinc does; the internal metadata override is kept separate for controlled emission
        // comparisons.
        let metadata_version = self
            .metadata_version
            .unwrap_or_else(|| self.language_settings.language_version.metadata_version());
        JvmBackend::new(classpath)
            .with_class_major(self.jvm_target_major)
            .with_enable_preview(self.jvm_enable_preview)
            .with_jvm_default(self.jvm_default)
            .with_java_parameters(self.java_parameters)
            .with_lambda_modes(self.lambda_modes)
            .with_string_concat(self.string_concat)
            .with_when_expressions(self.when_expressions)
            .with_inline_scopes_numbers(self.inline_scopes_numbers)
            .with_param_assertions(!self.no_param_assertions)
            .with_new_java_annotation_targets(!self.no_new_java_annotation_targets)
            .with_call_assertions(!self.no_call_assertions)
            .with_receiver_assertions(!self.no_receiver_assertions)
            .with_annotations_in_metadata(
                self.language_settings.features.has("AnnotationsInMetadata"),
            )
            .with_pre_release_metadata(self.language_settings.features.is_pre_release())
            .with_metadata_version(Some(metadata_version))
    }

    /// Replace the source/API level after ordinary command-line parsing while preserving every
    /// other language setting that parsing selected. The conformance harness uses this for Kotlin
    /// 1.x levels which current kotlinc still models but no longer accepts on its public CLI.
    pub fn override_language_versions(
        &mut self,
        language_version: LanguageVersion,
        api_version: Option<LanguageVersion>,
        feature_settings: &[krusty::features::FeatureSetting],
    ) -> Result<(), String> {
        let settings = LanguageSettings::for_release(
            self.language_settings.features.release(),
            language_version,
            api_version,
            feature_settings,
        )?;
        self.install_language_settings(settings);
        Ok(())
    }

    /// Apply the non-version language modes retained by [`Options`] to a freshly based setting.
    /// Both normal CLI finalization and the typed conformance override go through this boundary so
    /// changing the version cannot discard opt-ins, explicit-API mode, or assertion mode.
    pub(super) fn install_language_settings(&mut self, mut settings: LanguageSettings) {
        if let Some(mode) = &self.explicit_api {
            settings.features.apply_explicit_api_mode(mode);
        }
        if let Some(mode) = &self.return_value_checker {
            settings.features.apply_return_value_checker_mode(mode);
        }
        if let Some(mode) = &self.explicit_return_types {
            settings.features.apply_explicit_return_types_mode(mode);
        }
        if let Some(mode) = &self.assertions {
            settings.features.apply_assertions_mode(mode);
        }
        for marker in &self.opt_in {
            settings.features.opt_in(marker);
        }
        if self.jvm_default_explicit {
            settings.features.set(
                "JvmDefaultEnableByDefault",
                self.jvm_default != JvmDefaultMode::Disable,
            );
        }
        settings.features = settings.features.with_fixes(self.quirk_fixes);
        self.language_settings = settings;
    }
}

/// Something wrong with a user-supplied `-cp` entry, found before analysis opens it.
///
/// The classpath reader drops an entry it cannot open WITHOUT saying so, and the compile then reads
/// as a resolution failure ("unresolved reference 'kotlinx'") that nothing in the output ties to
/// the jar. kotlinc warns in both cases and continues; so does krusty, in kotlinc's words for the
/// missing case, so the cause is on stderr the moment it happens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClasspathEntryProblem {
    /// The path does not exist. kotlinc: `warning: classpath entry points to a non-existent location`.
    Missing(PathBuf),
    /// The path exists but cannot be read, or names an archive that does not open as one.
    Unreadable { path: PathBuf, reason: String },
}

impl std::fmt::Display for ClasspathEntryProblem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(path) => write!(
                formatter,
                "warning: classpath entry points to a non-existent location: {}",
                path.display()
            ),
            Self::Unreadable { path, reason } => write!(
                formatter,
                "warning: cannot read classpath entry {}: {reason}",
                path.display()
            ),
        }
    }
}

/// Classify every user-supplied classpath entry. A directory only has to be listable; an archive
/// (`.jar`/`.zip`) has to open as one; any other file (a JDK `lib/modules` jimage, say) only has to
/// open — its format is the reader's business.
pub fn classpath_entry_problems(entries: &[PathBuf]) -> Vec<ClasspathEntryProblem> {
    entries
        .iter()
        .filter_map(|path| {
            if !path.exists() {
                return Some(ClasspathEntryProblem::Missing(path.clone()));
            }
            let reason = if path.is_dir() {
                std::fs::read_dir(path).err().map(|error| error.to_string())
            } else {
                match std::fs::File::open(path) {
                    Err(error) => Some(error.to_string()),
                    Ok(file) => {
                        let is_archive = path
                            .extension()
                            .and_then(|extension| extension.to_str())
                            .is_some_and(|extension| {
                                extension.eq_ignore_ascii_case("jar")
                                    || extension.eq_ignore_ascii_case("zip")
                            });
                        if is_archive {
                            krusty::archive::open_file(file)
                                .err()
                                .map(|error| format!("not a readable archive ({error})"))
                        } else {
                            None
                        }
                    }
                }
            };
            reason.map(|reason| ClasspathEntryProblem::Unreadable {
                path: path.clone(),
                reason,
            })
        })
        .collect()
}

/// krusty's release version. Injected at build time via the `KRUSTY_VERSION` env var; the `just`
/// release recipe sets it to `<max-Kotlin-reference-version>-build.<n>` (e.g. 2.4.20-build.3, a
/// SemVer prerelease so builds stay strictly ordered). Falls back to the crate version for a plain
/// `cargo build`, so local dev builds still report something sensible.
pub const VERSION: &str = match option_env!("KRUSTY_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// Kotlin reference versions this build is validated against / supports, injected at build time from
/// the `kotlin-versions` manifest. Lets `krusty -version` advertise its supported Kotlins.
pub const KOTLIN_SUPPORT: &str = match option_env!("KRUSTY_KOTLIN_SUPPORT") {
    Some(v) => v,
    None => "unknown (dev build)",
};

/// The manifest's reference versions, for an error that names what `-Xkotlin-reference-version`
/// accepts.
fn supported_kotlin_versions() -> String {
    KotlinVersion::supported()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Human-facing `-version` output.
pub fn version_line() -> String {
    format!(
        "krusty {VERSION} (kotlinc-compatible Kotlin\u{2192}JVM compiler PoC)\nsupported Kotlin: {KOTLIN_SUPPORT}"
    )
}

pub const HELP: &str = "\
usage: krusty [options] <sources>

krusty is a memory-lean Kotlin\u{2192}JVM compiler PoC that aims to be a drop-in for kotlinc on the
supported language subset (kotlinc-equivalent ABI, verified by a differential harness).

Common options (kotlinc-compatible):
  -d <dir|jar>          destination for generated .class files (a directory or a .jar)
  -classpath / -cp <p>  classpath entries (dirs and .jars), ':'-separated
  -Xfriend-paths=<p,…>  classpath entries whose internal declarations are visible, ','-separated
  -module-name <name>   name of the generated <name>.kotlin_module (default: main)
  -jvm-target <v>        class-file version to emit (1.8→v52, 9→v53, …, 25→v69; default v52)
  -language-version <v>  source semantics to compile (accepted/default level follows kotlinc release)
  -api-version <v>       Kotlin API surface available to source (defaults to language version)
  -Xmetadata-version <v> internal artifact stamp for @kotlin.Metadata and the
                         .kotlin_module header (2.0–2.4; does not change semantics)
  -version              print version and exit
  -jvm-default <mode>   interface default-method strategy: enable | no-compatibility
                        (legacy -Xjvm-default=all | all-compatibility)
  -Xno-param-assertions omit JVM entry guards for non-null parameters
  -Xno-call-assertions  omit JVM assertions on platform-typed call results
  -Xno-new-java-annotation-targets omit Java 8 TYPE_USE/TYPE_PARAMETER target mirrors
  -Xlambdas=indy|class  emit lambdas through LambdaMetafactory, or as kotlin.jvm.internal.Lambda
                        classes
  -Xsam-conversions=indy|class emit SAM conversions through LambdaMetafactory or as classes
  -Xplugin=<jar>,<jar>  compiler plugins; built-in plugins run natively and unknown IR
                        plugins run via the JVM plugin host
  -P plugin:<id>:<key>=<value>
                        pass an option to a plugin
  -Xkotlin-reference-version=<v>
                        reproduce this supported kotlinc release (default: the newest)
  -Xfix-kotlinc-defects[=<quirk>,...]
                        fix the reference release's defects (programs it rejects or compiles
                        wrongly), or only the ones named, instead of reproducing them; output then
                        differs from kotlinc
  -Xjvm-platform-behavior[=<quirk>,...]
                        behave as kotlinc on the JVM where this platform's kotlinc differs from it
                        (an initialization order, a library function's answer), or only in the
                        quirks named; output then differs from this platform's kotlinc
  -Xkotlinc-native-runtime[=<quirk>,...]
                        on Kotlin/Native, reproduce the details of kotlinc-native's runtime that
                        krusty's faster runtime leaves out (the class behind a List), or only the
                        ones named
  -help                 print this help and exit

Sources may be .kt, .kts or .java files, or directories (scanned recursively).
Arguments are parsed by kotlinc's rules for the selected release. A kotlinc argument krusty does not
implement is an error, as are invalid values; an unknown option is kotlinc's own error or warning.
krusty never compiles a command line into anything other than what kotlinc would produce, except
where -Xfix-kotlinc-defects or -Xjvm-platform-behavior asks it to, and on Kotlin/Native in the
runtime details -Xkotlinc-native-runtime names.";

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::language_version::LanguageVersion;
    use krusty::plugins::registry::PluginDiagnostic;
    use krusty_jvm::ir_emit::LambdaMode;

    fn parse_args(args: &[&str]) -> Options {
        parse(args.iter().map(|s| s.to_string()))
    }

    /// Each entry point reads its arguments under its own platform's rules.
    #[test]
    fn each_parser_reads_under_its_own_compilation_target() {
        let argv = || ["a.kt".to_string()];
        assert_eq!(parse(argv()).compilation_target, CompilationTarget::Jvm);
        assert_eq!(
            parse_native(argv()).compilation_target,
            CompilationTarget::Native
        );
    }

    /// A caller's options are read in the argument table of the release its driver chose, for
    /// every supported release: language arguments are recognized with their occupancy, and an
    /// argument of the compilation alone is not a language argument.
    #[test]
    fn language_arguments_are_read_in_the_chosen_release_table() {
        for release in KotlinVersion::supported() {
            assert_eq!(
                language_argument(release, "-language-version"),
                Some(LanguageArgument::WithValue),
                "{release}"
            );
            assert_eq!(
                language_argument(release, "-language-version=2.4"),
                Some(LanguageArgument::Alone),
                "{release}"
            );
            assert_eq!(
                language_argument(release, "-XXLanguage:+ContextParameters"),
                Some(LanguageArgument::Alone),
                "{release}"
            );
            assert_eq!(language_argument(release, "-d"), None, "{release}");
            assert_eq!(
                argument_occupancy(release, "-d"),
                Some(LanguageArgument::WithValue),
                "{release}"
            );
            assert_eq!(
                argument_occupancy(release, "-no-such-argument"),
                None,
                "{release}"
            );
        }
    }

    /// `-progressive` accepts a release whose progressive features are all modeled, and turns
    /// them on; every supported release's are.
    #[test]
    fn progressive_turns_on_every_modeled_progressive_feature() {
        for release in KotlinVersion::supported() {
            let release = release.to_string();
            let o = parse_args(&[
                &format!("-Xkotlin-reference-version={release}"),
                "-progressive",
                "f.kt",
            ]);
            assert_eq!(o.errors, Vec::<String>::new(), "kotlinc {release}");
            assert!(
                o.language_settings
                    .features
                    .has("ReportTypeVarianceConflictsInDnnAndFlexible"),
                "kotlinc {release}"
            );
        }
        let o = parse_args(&["-Xkotlin-reference-version=2.4.21", "-progressive", "f.kt"]);
        for feature in [
            "ReportReificationProblemsInDnnAndFlexible",
            "ForbidAnnotationsTypeArgumentsAndParenthesesForPackageQualifier",
        ] {
            assert!(o.language_settings.features.has(feature), "{feature}");
        }
    }

    /// `-Xkotlin-reference-version` selects a supported release and refuses any other, rather than
    /// silently reproducing a different kotlinc than the one asked for.
    #[test]
    fn the_reference_version_flag_accepts_only_supported_releases() {
        let parsed = parse_args(&["-Xkotlin-reference-version=2.4.21", "x.kt"]);
        assert_eq!(
            parsed.kotlin_reference_version,
            Some(KotlinVersion::V2_4_21)
        );
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        for bad in ["2.3.0", "2.4", "2.4.20", "latest", ""] {
            let parsed = parse_args(&[&format!("-Xkotlin-reference-version={bad}"), "x.kt"]);
            assert_eq!(parsed.kotlin_reference_version, None, "{bad:?}");
            assert_eq!(parsed.errors.len(), 1, "{bad:?}: {:?}", parsed.errors);
        }
    }

    /// `-Xfix-kotlinc-defects` and `-Xjvm-platform-behavior` are krusty's own switches: they are
    /// read before kotlinc's table, so they are neither unknown arguments nor sources, and the
    /// default reproduces every quirk.
    #[test]
    fn the_quirk_fix_flags_are_krustys_own_switches() {
        use krusty::kotlin_version::{Quirk, QuirkFixes, QuirkKind};
        let defects = QuirkFixes::all(QuirkKind::Defect);
        let platform = QuirkFixes::all(QuirkKind::PlatformBehavior);
        let parsed = parse_args(&["-Xfix-kotlinc-defects", "x.kt"]);
        assert_eq!(parsed.quirk_fixes, defects);
        assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
        assert_eq!(parsed.errors, Vec::<String>::new());
        assert_eq!(parsed.unknown_extra_flags, Vec::<String>::new());
        assert_eq!(parsed.ignored, Vec::<String>::new());
        let both = parse_args(&["-Xjvm-platform-behavior", "-Xfix-kotlinc-defects", "x.kt"]);
        assert_eq!(both.quirk_fixes, defects.union(platform));
        let named = parse_args(&[
            "-Xjvm-platform-behavior=ArrayListAddAllGrowsBeforeReadingItsArgument",
            "x.kt",
        ]);
        assert!(named
            .quirk_fixes
            .fixes(Quirk::ArrayListAddAllGrowsBeforeReadingItsArgument));
        let unknown = parse_args(&["-Xfix-kotlinc-defects=Nothing", "x.kt"]);
        let refusal = QuirkFixes::from_argument("-Xfix-kotlinc-defects=Nothing")
            .expect("a fix argument")
            .expect_err("no quirk is named Nothing");
        assert_eq!(unknown.errors, [refusal]);
        assert_eq!(parse_args(&["x.kt"]).quirk_fixes, QuirkFixes::NONE);
        let after_separator = parse_args(&["--", "-Xfix-kotlinc-defects"]);
        assert_eq!(after_separator.quirk_fixes, QuirkFixes::NONE);
    }

    #[test]
    fn inline_scopes_numbers_is_read_not_refused() {
        for release in KotlinVersion::supported() {
            let reference = format!("-Xkotlin-reference-version={release}");
            let parsed = parse_args(&[&reference, "-Xuse-inline-scopes-numbers", "x.kt"]);
            assert!(parsed.inline_scopes_numbers);
            assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
            assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
            assert!(!parse_args(&[&reference, "x.kt"]).inline_scopes_numbers);
            if parsed
                .language_settings
                .features
                .table()
                .get("JvmInlineScopesNumbers")
                .is_some()
            {
                let manual =
                    parse_args(&[&reference, "-XXLanguage:+JvmInlineScopesNumbers", "x.kt"]);
                assert!(manual.errors.is_empty(), "{:?}", manual.errors);
                assert!(manual.inline_scopes_numbers);
                let combined = parse_args(&[
                    &reference,
                    "-Xuse-inline-scopes-numbers",
                    "-XXLanguage:-JvmInlineScopesNumbers",
                    "x.kt",
                ]);
                assert!(combined.errors.is_empty(), "{:?}", combined.errors);
                assert!(combined.inline_scopes_numbers);
            }
        }
    }

    /// Every assertion flag must reach `Options`, not fall through to `ignored`: a missing match arm
    /// is silent, and the build would keep emitting guards it asked to have removed.
    #[test]
    fn assertion_flags_are_read_not_ignored() {
        let parsed = parse_args(&[
            "-Xno-param-assertions",
            "-Xno-call-assertions",
            "-Xno-receiver-assertions",
            "x.kt",
        ]);
        assert!(parsed.no_param_assertions);
        assert!(parsed.no_call_assertions);
        assert!(parsed.no_receiver_assertions);
        assert!(
            !parsed
                .ignored
                .iter()
                .any(|entry| entry.contains("assertions")),
            "no assertion flag may be reported as unsupported: {:?}",
            parsed.ignored
        );
        assert_eq!(parsed.sources, vec!["x.kt".to_string()]);

        let default = parse_args(&["x.kt"]);
        assert!(!default.no_param_assertions);
        assert!(!default.no_call_assertions);
        assert!(!default.no_receiver_assertions);
        assert!(!default.no_new_java_annotation_targets);

        let no_java8_targets = parse_args(&["-Xno-new-java-annotation-targets", "x.kt"]);
        assert!(no_java8_targets.no_new_java_annotation_targets);
        assert!(
            no_java8_targets.errors.is_empty(),
            "{:?}",
            no_java8_targets.errors
        );
        assert!(
            no_java8_targets.ignored.is_empty(),
            "{:?}",
            no_java8_targets.ignored
        );
    }

    /// `-Xconsistent-data-class-copy-visibility` is genuinely modeled (a `LangFeatures` toggle the
    /// backend reads), so it must land in `features`, never in `ignored` — the Bazel worker refuses
    /// any request whose kotlinc options parse to a non-empty `ignored`.
    #[test]
    fn consistent_copy_visibility_is_modeled_not_ignored() {
        let parsed = parse_args(&["-Xconsistent-data-class-copy-visibility", "x.kt"]);
        assert!(
            parsed.ignored.is_empty(),
            "the flag must not be reported as unsupported: {:?}",
            parsed.ignored
        );
        assert!(parsed
            .language_settings
            .features
            .has("DataClassCopyRespectsConstructorVisibility"));
        assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
    }

    /// `-Xcontext-parameters` is already on at this language level. Recognizing the spelling is
    /// what keeps it out of `ignored`; the worker refuses a request with anything there.
    #[test]
    fn context_parameters_flag_is_modeled_not_ignored() {
        let parsed = parse_args(&["-Xcontext-parameters", "x.kt"]);
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(parsed.language_settings.features.has("ContextParameters"));
        assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
    }

    /// Explicit backing fields are on at language level 2.4. The `-X` spelling is redundant,
    /// as it is for kotlinc, and must still be modeled so it never lands in `ignored`.
    #[test]
    fn explicit_backing_fields_flag_is_modeled_not_ignored() {
        assert!(parse_args(&["x.kt"])
            .language_settings
            .features
            .has("ExplicitBackingFields"));
        let parsed = parse_args(&["-Xexplicit-backing-fields", "x.kt"]);
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(parsed
            .language_settings
            .features
            .has("ExplicitBackingFields"));
        assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
    }

    /// `-Xcollection-literals`, `-Xcontext-sensitive-resolution`, and
    /// `-Xexplicit-context-arguments` name modeled features; each defaults off here and enables its
    /// feature without leaving an ignored or refused flag.
    #[test]
    fn modeled_25_language_flags_enable_their_features() {
        for (flag, feature) in [
            ("-Xcollection-literals", "CollectionLiterals"),
            (
                "-Xcontext-sensitive-resolution",
                "ContextSensitiveResolutionUsingExpectedType",
            ),
            ("-Xexplicit-context-arguments", "ExplicitContextArguments"),
        ] {
            assert!(
                !parse_args(&["x.kt"])
                    .language_settings
                    .features
                    .has(feature),
                "{feature} must default off"
            );
            let parsed = parse_args(&[flag, "x.kt"]);
            assert!(parsed.ignored.is_empty(), "{flag}: {:?}", parsed.ignored);
            assert!(parsed.errors.is_empty(), "{flag}: {:?}", parsed.errors);
            assert!(
                parsed.language_settings.features.has(feature),
                "{flag} must enable {feature}"
            );
            assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
        }
    }

    #[test]
    fn name_based_destructuring_only_syntax_is_modeled_not_ignored() {
        let parsed = parse_args(&["-Xname-based-destructuring=only-syntax", "x.kt"]);
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(parsed
            .language_settings
            .features
            .has("NameBasedDestructuring"));
        assert!(!parsed
            .language_settings
            .features
            .has("EnableNameBasedDestructuringShortForm"));
        assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
    }

    #[test]
    fn feature_argument_values_cannot_enable_unmodeled_semantics() {
        let parsed = parse_args(&["-Xname-based-destructuring=name-mismatch", "x.kt"]);
        assert_eq!(
            parsed.errors,
            ["krusty does not implement the language feature \
              'DeprecateNameMismatchInShortDestructuringWithParentheses' selected by \
              '-Xname-based-destructuring'"
                .to_string()]
        );
    }

    /// `complete` also enables the name-based short form, which switches off the only check the
    /// name-mismatch deprecation feeds, so the mode needs nothing krusty does not model.
    #[test]
    fn complete_name_based_destructuring_enables_the_short_form() {
        let parsed = parse_args(&["-Xname-based-destructuring=complete", "x.kt"]);
        assert_eq!(parsed.errors, Vec::<String>::new());
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        let features = &parsed.language_settings.features;
        for feature in [
            "NameBasedDestructuring",
            "DeprecateNameMismatchInShortDestructuringWithParentheses",
            "EnableNameBasedDestructuringShortForm",
        ] {
            assert!(features.has(feature), "{feature}");
        }
    }

    #[test]
    fn a_false_boolean_feature_flag_does_not_enable_the_feature() {
        let parsed = parse_args(&[
            "-language-version",
            "2.2",
            "-Xcontext-parameters=false",
            "x.kt",
        ]);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(!parsed.language_settings.features.has("ContextParameters"));
    }

    /// `indy` is what krusty emits, so asking for it is honored silently. Any other value asks for a
    /// shape krusty cannot emit and must be reported — compiling `class` as `indy` would hand the
    /// build a different set of class files than it asked for.
    #[test]
    fn both_lambda_strategies_are_accepted_and_unknown_values_fail() {
        for flag in ["-Xlambdas=indy", "-Xsam-conversions=indy"] {
            let parsed = parse_args(&[flag, "x.kt"]);
            assert!(
                parsed.ignored.is_empty(),
                "{flag} matches what krusty emits: {:?}",
                parsed.ignored
            );
            assert!(parsed.errors.is_empty(), "{flag}: {:?}", parsed.errors);
            assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
        }
        // `class` selects the synthetic-lambda-class strategy, which the emitter now implements;
        // it must parse into that mode rather than be reported.
        for flag in ["-Xlambdas=class", "-Xsam-conversions=class"] {
            let parsed = parse_args(&[flag, "x.kt"]);
            assert!(parsed.errors.is_empty(), "{flag}: {:?}", parsed.errors);
            let selected = if flag.starts_with("-Xlambdas") {
                parsed.lambda_modes.lambdas
            } else {
                parsed.lambda_modes.sam_conversions
            };
            assert_eq!(selected, LambdaMode::Class, "{flag}");
        }
        let parsed = parse_args(&["-Xlambdas=class", "-Xsam-conversions=indy", "x.kt"]);
        assert_eq!(parsed.lambda_modes.lambdas, LambdaMode::Class);
        assert_eq!(parsed.lambda_modes.sam_conversions, LambdaMode::Indy);
        // A value naming NEITHER strategy still fails: it would otherwise compile as one of them.
        let parsed = parse_args(&["-Xlambdas=nonesuch", "x.kt"]);
        assert!(
            parsed.errors.iter().any(|entry| entry.contains("nonesuch")),
            "an unknown strategy must FAIL the compile: {:?}",
            parsed.errors
        );
    }

    #[test]
    fn jvm_default_mode_is_read_in_both_spellings() {
        use krusty_jvm::ir_emit::JvmDefaultMode;
        // The current spelling.
        for (value, expected) in [
            ("enable", JvmDefaultMode::Enable),
            ("no-compatibility", JvmDefaultMode::NoCompatibility),
        ] {
            assert_eq!(
                parse_args(&[&format!("-jvm-default={value}"), "x.kt"]).jvm_default,
                expected,
                "-jvm-default={value}"
            );
            assert_eq!(
                parse_args(&["-jvm-default", value, "x.kt"]).jvm_default,
                expected,
                "-jvm-default {value}"
            );
        }
        // The legacy `-Xjvm-default` spelling, with the mapping IntelliJ's own build applies
        // (build/compiler-options.bzl): `all` is today's `no-compatibility`, and `all-compatibility`
        // is today's `enable`. Reading `all` as "enable" would emit a `$DefaultImpls` class the
        // project deliberately does not have.
        for (value, expected) in [
            ("all", JvmDefaultMode::NoCompatibility),
            ("all-compatibility", JvmDefaultMode::Enable),
        ] {
            assert_eq!(
                parse_args(&[&format!("-Xjvm-default={value}"), "x.kt"]).jvm_default,
                expected,
                "-Xjvm-default={value}"
            );
        }
    }

    /// kotlinc reads `-Xbackend-threads` as a thread count, with `0` for one per core.
    #[test]
    fn backend_threads_sets_the_worker_thread_count() {
        let threads = |args: &[&str]| parse_args(args).worker_threads.map(|n| n.get());
        assert_eq!(threads(&["x.kt"]), None);
        assert_eq!(threads(&["-Xbackend-threads=3", "x.kt"]), Some(3));
        assert_eq!(threads(&["-Xbackend-threads=0", "x.kt"]), None);
        // The last occurrence wins, as for every single-valued kotlinc argument.
        assert_eq!(
            threads(&["-Xbackend-threads=3", "-Xbackend-threads=0", "x.kt"]),
            None
        );
    }

    /// kotlinc's own words for a value that is not a thread count (measured on 2.5.0).
    #[test]
    fn backend_threads_rejects_what_kotlinc_rejects() {
        for (value, error) in [
            (
                "x",
                "cannot parse -Xbackend-threads value: \"x\". Please use an integer number",
            ),
            (
                "",
                "cannot parse -Xbackend-threads value: \"\". Please use an integer number",
            ),
            ("-1", "-Xbackend-threads value cannot be negative"),
        ] {
            let opts = parse_args(&[&format!("-Xbackend-threads={value}"), "x.kt"]);
            assert_eq!(opts.errors, [error], "-Xbackend-threads={value}");
            assert_eq!(opts.worker_threads, None);
        }
    }

    /// An explicit `-jvm-default` mode decides whether the frontend sees JVM default methods as on,
    /// which is what lets a Kotlin interface call a Java default member through `super` when
    /// `AllowSuperCallToJavaInterface` is off; with no mode, the language version's own switch stays.
    #[test]
    fn an_explicit_jvm_default_mode_sets_the_jvm_default_language_feature() {
        let feature = |args: &[&str]| {
            parse_args(args)
                .language_settings
                .features
                .has("JvmDefaultEnableByDefault")
        };
        let default = feature(&["x.kt"]);
        assert!(default, "enabled by default on the newest language version");
        for (flag, enabled) in [
            ("-jvm-default=enable", true),
            ("-jvm-default=no-compatibility", true),
            ("-jvm-default=disable", false),
            ("-Xjvm-default=all", true),
            ("-Xjvm-default=all-compatibility", true),
            ("-Xjvm-default=disable", false),
        ] {
            assert_eq!(feature(&[flag, "x.kt"]), enabled, "{flag}");
        }
    }

    #[test]
    fn jvm_default_defaults_to_kotlincs_own_default() {
        use krusty_jvm::ir_emit::JvmDefaultMode;
        assert_eq!(
            parse_args(&["x.kt"]).jvm_default,
            JvmDefaultMode::Enable,
            "kotlinc 2.2+ defaults to `enable`"
        );
    }

    /// Every value kotlinc accepts selects a shape krusty emits; a value it does not accept is fatal
    /// rather than quietly compiled as the default, which would hand the build a different interface
    /// shape than it asked for.
    #[test]
    fn an_unknown_jvm_default_value_is_fatal_and_every_real_one_is_accepted() {
        use krusty_jvm::ir_emit::JvmDefaultMode;
        for (value, expected) in [
            ("disable", JvmDefaultMode::Disable),
            ("enable", JvmDefaultMode::Enable),
            ("no-compatibility", JvmDefaultMode::NoCompatibility),
        ] {
            let parsed = parse_args(&[&format!("-jvm-default={value}"), "x.kt"]);
            assert_eq!(parsed.jvm_default, expected, "-jvm-default={value}");
            assert!(parsed.errors.is_empty(), "{value}: {:?}", parsed.errors);
        }
        let parsed = parse_args(&["-jvm-default=sideways", "x.kt"]);
        assert!(
            parsed.errors.iter().any(|entry| entry.contains("sideways")),
            "an unknown value must fail the invocation: {:?}",
            parsed.errors
        );
    }

    /// kotlinc still reads an `-X…` value from the next argument, with a warning that the form is
    /// obsolete (measured on 2.4.20): `-Xjvm-default x.kt` takes `x.kt` as the mode.
    #[test]
    fn the_legacy_spelling_takes_the_next_argument_with_kotlincs_warning() {
        let parsed = parse_args(&["-Xjvm-default", "all", "x.kt"]);
        assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
        assert_eq!(
            parsed.jvm_default,
            JvmDefaultMode::parse_legacy("all").unwrap()
        );
        assert_eq!(
            parsed.argument_warnings,
            vec!["Advanced option value is passed in an obsolete form. Please use the '=' character to specify the value: -Xjvm-default=..."]
        );
    }

    #[test]
    fn an_unknown_jvm_default_value_is_reported_and_changes_nothing() {
        use krusty_jvm::ir_emit::JvmDefaultMode;
        let parsed = parse_args(&["-jvm-default=sideways", "x.kt"]);
        assert_eq!(parsed.jvm_default, JvmDefaultMode::Enable);
        assert!(
            parsed.errors.iter().any(|entry| entry.contains("sideways")),
            "an invalid value must be rejected, not silently accepted: {:?}",
            parsed.errors
        );
        assert_eq!(parsed.sources, vec!["x.kt".to_string()]);
    }

    /// The unconditional assertion modes and kotlinc's default `legacy` reach the frontend; the
    /// `jvm` shape and an unknown mode are refused, the unknown one in kotlinc's words.
    #[test]
    fn assertions_select_the_modes_krusty_emits() {
        for (mode, feature) in [
            ("always-enable", "AssertionsAlwaysEnable"),
            ("always-disable", "AssertionsAlwaysDisable"),
            ("legacy", "AssertionsLegacy"),
        ] {
            let parsed = parse_args(&[&format!("-Xassertions={mode}"), "x.kt"]);
            assert_eq!(parsed.errors, Vec::<String>::new(), "{mode}");
            assert!(parsed.language_settings.features.has(feature), "{mode}");
        }
        assert_eq!(
            parse_args(&["-Xassertions=jvm", "x.kt"]).errors,
            vec!["-Xassertions=jvm selects an output shape krusty does not emit"]
        );
        assert_eq!(
            parse_args(&["-Xassertions=sideways", "x.kt"]).errors,
            vec![
                "unknown assertions mode: sideways, supported modes: [always-enable, always-disable, jvm, legacy]"
            ]
        );
    }

    #[test]
    fn string_concat_selects_the_build_shape() {
        for (argument, mode) in [
            ("-Xstring-concat=inline", StringConcatMode::Inline),
            (
                "-Xstring-concat=indy-with-constants",
                StringConcatMode::IndyWithConstants,
            ),
            ("-Xstring-concat=indy", StringConcatMode::Indy),
        ] {
            let parsed = parse_args(&[argument, "x.kt"]);
            assert_eq!(parsed.errors, Vec::<String>::new());
            assert_eq!(parsed.string_concat, mode);
        }
        assert_eq!(
            parse_args(&["x.kt"]).string_concat,
            StringConcatMode::IndyWithConstants
        );
        assert_eq!(
            parse_args(&["-Xstring-concat=sideways", "x.kt"]).errors,
            vec![
                "unknown `-Xstring-concat` mode: sideways\nSupported modes: inline, indy-with-constants, indy"
            ]
        );
    }

    #[test]
    fn when_expressions_modes_follow_the_target() {
        let inline = parse_args(&["-jvm-target", "25", "-Xwhen-expressions=inline", "x.kt"]);
        assert_eq!(inline.when_expressions, WhenExpressionMode::Inline);
        assert!(inline.errors.is_empty());
        assert!(inline.warnings.is_empty());

        let indy = parse_args(&["-jvm-target", "21", "-Xwhen-expressions=indy", "x.kt"]);
        assert_eq!(indy.when_expressions, WhenExpressionMode::Indy);
        assert!(indy.errors.is_empty());
        assert!(indy.warnings.is_empty());

        let below_21 = parse_args(&["-jvm-target", "17", "-Xwhen-expressions=indy", "x.kt"]);
        assert!(below_21.errors.is_empty());
        assert_eq!(
            below_21.warnings,
            [CliWarning {
                name: Some(krusty::diag::names::COMPILER_ARGUMENTS_WARNING),
                leveled: true,
                message: "`-Xwhen-expressions=indy` does nothing with JVM target `17`.".into(),
            }]
        );
        assert_eq!(
            parse_args(&["-Xwhen-expressions=sideways", "x.kt"]).errors,
            vec!["unknown `-Xwhen-expressions` mode: sideways\nSupported modes: inline, indy"]
        );
    }

    #[test]
    fn kotlinc_style_flags() {
        let o = parse_args(&[
            "-d",
            "out.jar",
            "-cp",
            "a.jar:b/classes",
            "-module-name",
            "lib",
            "x.kt",
        ]);
        assert_eq!(o.dest, PathBuf::from("out.jar"));
        assert_eq!(
            o.classpath,
            vec![PathBuf::from("a.jar"), PathBuf::from("b/classes")]
        );
        assert_eq!(o.module_name, "lib");
        assert_eq!(o.sources, vec!["x.kt".to_string()]);
    }

    #[test]
    fn kotlinc_friend_paths_are_preserved_separately_from_the_classpath() {
        let o = parse_args(&[
            "-cp",
            "ordinary.jar:friend/classes",
            "-Xfriend-paths=friend/classes,second.jar",
            "x.kt",
        ]);
        // kotlinc splits friend paths on `,`, not on the path separator.
        assert_eq!(
            o.friend_paths,
            vec![PathBuf::from("friend/classes"), PathBuf::from("second.jar")]
        );
        assert_eq!(
            o.classpath,
            vec![
                PathBuf::from("ordinary.jar"),
                PathBuf::from("friend/classes")
            ]
        );
    }

    #[test]
    fn source_inputs_follow_shared_batch_capabilities() {
        let o = parse_args(&["main.kt", "script.kts", "Other.java"]);
        assert_eq!(
            o.sources,
            vec![
                "main.kt".to_string(),
                "script.kts".to_string(),
                "Other.java".to_string()
            ]
        );
        assert!(o.ignored.is_empty());
    }

    /// One well-formed spelling of an argument: `-name` for a boolean, `-name=value` otherwise,
    /// with a legal value for a feature switch.
    fn well_formed(spec: &kotlinc_arguments::ArgumentSpec) -> String {
        match spec.kind {
            kotlinc_arguments::ValueKind::Bool => spec.name.clone(),
            _ if spec.name == "-XXLanguage" => "-XXLanguage:+ContextParameters".to_string(),
            _ => {
                let value = spec.legal_values().first().copied().unwrap_or("x");
                format!("{}={value}", spec.name)
            }
        }
    }

    /// Every current argument of every supported release takes the path its disposition names:
    /// an unsupported argument is refused and nothing else is reported, an inert one is accepted
    /// silently, and an applied one is never refused.
    #[test]
    fn every_kotlinc_argument_takes_its_dispositions_path() {
        for version in KotlinVersion::supported() {
            let catalog = Catalog::for_version(version).unwrap();
            for spec in catalog.arguments() {
                // kotlinc itself rejects an obsolete argument and only warns about a removed one.
                if spec.origin == Origin::Removed || spec.obsolete {
                    continue;
                }
                let argument = well_formed(spec);
                let reference = format!("-Xkotlin-reference-version={version}");
                let parsed = parse_args(&[&reference, &argument, "f.kt"]);
                let refusal =
                    format!("krusty does not implement the kotlinc argument '{argument}'");
                let context = format!("kotlinc {version} {argument}");
                match kotlinc_arguments::disposition::of(&spec.name) {
                    Some(Disposition::Unsupported) => {
                        assert_eq!(parsed.errors, vec![refusal], "{context}");
                        assert_eq!(parsed.argument_errors, Vec::<String>::new(), "{context}");
                        assert_eq!(parsed.ignored, Vec::<String>::new(), "{context}");
                    }
                    Some(Disposition::Inert) => {
                        assert_eq!(parsed.errors, Vec::<String>::new(), "{context}");
                        assert_eq!(parsed.argument_errors, Vec::<String>::new(), "{context}");
                        assert_eq!(parsed.ignored, Vec::<String>::new(), "{context}");
                    }
                    Some(Disposition::Applied) => {
                        assert!(!parsed.errors.contains(&refusal), "{context}");
                    }
                    None => panic!("{context} has no disposition"),
                }
            }
        }
    }

    /// A fragment name declared twice, in one `-Xfragments` list or in repeated arguments, is
    /// one fragment, as in kotlinc; a second distinct name the leaf does not refine is refused.
    #[test]
    fn a_repeated_fragment_name_is_one_fragment() {
        for fragments in [
            &["-Xfragments=main,main"][..],
            &["-Xfragments=main", "-Xfragments=main"],
        ] {
            let mut args = fragments.to_vec();
            args.extend(["-Xfragment-sources=main:f.kt", "f.kt"]);
            let parsed = parse_args(&args);
            assert_eq!(parsed.errors, Vec::<String>::new(), "{fragments:?}");
            assert_eq!(
                parsed.configuration_errors,
                Vec::<String>::new(),
                "{fragments:?}"
            );
            assert_eq!(parsed.sources, vec!["f.kt".to_string()], "{fragments:?}");
        }
        let parsed = parse_args(&[
            "-Xfragments=main",
            "-Xfragments=other,main",
            "-Xfragment-sources=main:f.kt",
            "f.kt",
        ]);
        assert_eq!(
            parsed.errors,
            vec!["krusty compiles fragments the leaf refines, but `other` does not refine `main`"]
        );
        assert_eq!(parsed.configuration_errors, Vec::<String>::new());
    }

    /// A kotlinc argument krusty does not implement is an error; a `-X` flag kotlinc does not
    /// declare gets kotlinc's own warning; any other unknown option is kotlinc's error.
    #[test]
    fn accepts_standard_api_version_and_refuses_unimplemented_options() {
        let o = parse_args(&[
            "-include-runtime",
            "-api-version",
            "2.2",
            "-Xsomething",
            "f.kt",
        ]);
        assert_eq!(o.sources, vec!["f.kt".to_string()]);
        assert_eq!(o.language_settings.api_version, LanguageVersion::V2_2);
        assert_eq!(o.ignored, Vec::<String>::new());
        assert_eq!(
            o.errors,
            vec!["krusty does not implement the kotlinc argument '-include-runtime'"]
        );
        assert_eq!(
            o.argument_warnings,
            vec!["Flag is not supported by this version of the compiler: -Xsomething"]
        );
        assert_eq!(
            parse_args(&["-something", "f.kt"]).argument_errors,
            vec!["Invalid argument: -something"]
        );
    }

    /// Recorded from kotlinc: a level the release declares but no longer accepts is refused in
    /// its own words, naming the first level still accepted; the language level alone when both
    /// are retired.
    #[test]
    fn a_retired_language_or_api_version_names_the_first_accepted_one() {
        let compiler = krusty::kotlin_version::environment_release();
        let policy = krusty::features::LanguageVersionPolicy::for_release(compiler).unwrap();
        let first = policy.supported()[0];
        let retired = LanguageVersion::new(1, 9);
        assert!(policy.language(retired).unwrap().unsupported);
        let language = parse_args(&["-language-version", "1.9", "f.kt"]);
        assert_eq!(
            language.retired_version_error,
            Some(format!(
                "language version 1.9 is no longer supported; use version {first} or greater instead."
            ))
        );
        let api = parse_args(&["-api-version", "1.9", "f.kt"]);
        assert_eq!(
            api.retired_version_error,
            Some(format!(
                "API version 1.9 is no longer supported; use version {first} or greater instead."
            ))
        );
        let both = parse_args(&["-language-version", "1.9", "-api-version", "1.9", "f.kt"]);
        assert_eq!(both.retired_version_error, language.retired_version_error);
    }

    /// An argument error reported before the levels leaves the retired-level refusal in place.
    #[test]
    fn a_retired_language_version_is_refused_beside_an_unrelated_argument_error() {
        let compiler = krusty::kotlin_version::environment_release();
        let policy = krusty::features::LanguageVersionPolicy::for_release(compiler).unwrap();
        let first = policy.supported()[0];
        let parsed = parse_args(&[
            "-Xmetadata-version=bogus",
            "-language-version",
            "1.9",
            "f.kt",
        ]);
        assert_eq!(
            parsed.errors,
            [format!(
                "unknown metadata version: bogus\nSupported metadata versions: {}",
                LanguageVersion::supported_metadata_stamps_text()
            )]
        );
        assert_eq!(
            parsed.retired_version_error,
            Some(format!(
                "language version 1.9 is no longer supported; use version {first} or greater instead."
            )),
        );
    }

    /// Public `-language-version` selects source semantics. `-Xmetadata-version` remains an
    /// independent internal emission override on the same bounded 2.0–2.4 version domain.
    #[test]
    fn language_version_selects_semantics_and_the_stamp_override_stays_internal() {
        let parse_args = |arguments: &[&str]| {
            parse(
                std::iter::once("-Xkotlin-reference-version=2.4.21".to_owned())
                    .chain(arguments.iter().map(|argument| (*argument).to_owned())),
            )
        };
        let current = parse_args(&["-language-version", "2.4", "f.kt"]);
        assert!(current.errors.is_empty(), "{:?}", current.errors);
        assert_eq!(
            current.language_settings.language_version,
            LanguageVersion::V2_4
        );
        assert_eq!(current.language_settings.api_version, LanguageVersion::V2_4);
        assert_eq!(current.metadata_version, None);
        assert_eq!(current.sources, vec!["f.kt".to_string()]);

        let older = parse_args(&["-language-version", "2.2", "f.kt"]);
        assert!(older.errors.is_empty(), "{:?}", older.errors);
        assert_eq!(
            older.language_settings.language_version,
            LanguageVersion::V2_2
        );
        assert_eq!(older.language_settings.api_version, LanguageVersion::V2_2);
        assert_eq!(older.metadata_version, None);
        assert!(older.language_settings.features.has("WhenGuards"));
        assert!(!older.language_settings.features.has("ContextParameters"));

        let explicitly_enabled = parse_args(&[
            "-XXLanguage:+ContextParameters",
            "-language-version",
            "2.2",
            "f.kt",
        ]);
        assert!(
            explicitly_enabled.errors.is_empty(),
            "{:?}",
            explicitly_enabled.errors
        );
        assert_eq!(
            explicitly_enabled.language_settings.language_version,
            LanguageVersion::V2_2
        );
        assert!(explicitly_enabled
            .language_settings
            .features
            .has("ContextParameters"));

        let older_api = parse_args(&["-language-version", "2.4", "-api-version", "2.2", "f.kt"]);
        assert!(older_api.errors.is_empty(), "{:?}", older_api.errors);
        assert_eq!(
            older_api.language_settings.api_version,
            LanguageVersion::V2_2
        );

        let newer_api = parse_args(&["-language-version", "2.2", "-api-version", "2.4", "f.kt"]);
        assert_eq!(
            newer_api.errors,
            ["-api-version (2.4) cannot be greater than -language-version (2.2).".to_owned()]
        );

        let stamp = parse_args(&["-Xmetadata-version", "2.2", "f.kt"]);
        assert_eq!(stamp.metadata_version, Some([2, 2, 0]));
        assert!(stamp.errors.is_empty(), "{:?}", stamp.errors);
        assert!(stamp.ignored.is_empty(), "{:?}", stamp.ignored);

        for experimental in [LanguageVersion::V2_5, LanguageVersion::V2_6] {
            let parsed = parse_args(&["-language-version", &experimental.to_string(), "f.kt"]);
            assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
            assert_eq!(parsed.language_settings.language_version, experimental);
            assert_eq!(parsed.language_settings.api_version, experimental);
            assert_eq!(parsed.warnings.len(), 1);
        }

        let supported = "2.0 (deprecated), 2.1 (deprecated), 2.2, 2.3, 2.4, 2.5 (experimental), 2.6 (experimental)";
        for bad in [
            "banana", "2", "2.4.0", "2.x", "-2.2", "+2.2", "0.0", "2.7", "999.1", "",
        ] {
            let language = parse_args(&["-language-version", bad, "f.kt"]);
            assert_eq!(
                language.errors,
                [format!(
                    "unknown language version: {bad}\nSupported language versions: {supported}"
                )],
                "{bad:?}"
            );
            let metadata = parse_args(&["-Xmetadata-version", bad, "f.kt"]);
            assert_eq!(metadata.metadata_version, None, "{bad:?}");
            assert_eq!(
                metadata.errors,
                [format!(
                    "unknown metadata version: {bad}\nSupported metadata versions: 2.0, 2.1, 2.2, 2.3, 2.4"
                )],
                "{bad:?}"
            );
        }

        assert_eq!(
            parse_args(&["-language-version"]).argument_errors,
            ["No value passed for argument -language-version".to_string()]
        );
        assert_eq!(
            parse_args(&["-Xmetadata-version"]).argument_errors,
            ["No value passed for argument -Xmetadata-version".to_string()]
        );

        let metadata = parse_args(&["-Xmetadata-version", "2.5", "f.kt"]);
        assert_eq!(
            metadata.errors,
            ["unknown metadata version: 2.5\nSupported metadata versions: 2.0, 2.1, 2.2, 2.3, 2.4".to_owned()]
        );
    }

    /// Raw language toggles are read against the selected kotlinc release's table, as kotlinc
    /// reads them: a release-declared feature krusty models is applied; an invented one, or one
    /// the release does not declare, is reported in kotlinc's words and skipped.
    #[test]
    fn xxlanguage_uses_the_selected_releases_feature_table() {
        let modeled = parse_args(&[
            "-Xkotlin-reference-version=2.4.21",
            "-XXLanguage:+FullValueClasses",
            "f.kt",
        ]);
        assert!(modeled.errors.is_empty(), "{:?}", modeled.errors);
        assert!(modeled.language_settings.features.has("FullValueClasses"));

        let (release, feature) = ("2.4.21", "ShapeKrustyDoesNotModel");
        {
            let unknown = parse_args(&[
                &format!("-Xkotlin-reference-version={release}"),
                &format!("-XXLanguage:+{feature}"),
                "f.kt",
            ]);
            assert!(unknown.errors.is_empty(), "{:?}", unknown.errors);
            assert_eq!(
                unknown.language_feature_problems,
                [ArgumentProblem::warning(format!(
                    "Unknown language feature '{feature}' in passed internal argument \
                     '-XXLanguage:+{feature}'"
                ))]
            );
            assert!(!unknown.language_settings.features.has(feature));
        }
    }

    /// A release-known `-XXLanguage` setting reaches the shared feature set. This is kotlinc's raw,
    /// unsafe feature interface, not a second support declaration: the compiler phases that own a
    /// feature consume the same identity, and conformance runs use this channel for upstream test
    /// directives. As in kotlinc, enabling a progressive feature is left out of the unsafe-arguments
    /// notice and disabling one is listed.
    #[test]
    fn xxlanguage_applies_a_release_known_feature_without_a_second_capability_list() {
        let enabled = parse_args(&[
            "-Xkotlin-reference-version=2.4.21",
            "-XXLanguage:+ErrorAboutDataClassCopyVisibilityChange",
            "f.kt",
        ]);
        assert!(enabled.errors.is_empty(), "{:?}", enabled.errors);
        assert!(enabled.language_feature_problems.is_empty());
        assert!(enabled
            .language_settings
            .features
            .has("ErrorAboutDataClassCopyVisibilityChange"));
        let disabled = parse_args(&[
            "-Xkotlin-reference-version=2.4.21",
            "-XXLanguage:-ErrorAboutDataClassCopyVisibilityChange",
            "f.kt",
        ]);
        assert!(disabled.errors.is_empty(), "{:?}", disabled.errors);
        assert!(!disabled
            .language_settings
            .features
            .has("ErrorAboutDataClassCopyVisibilityChange"));
        assert_eq!(
            disabled.language_feature_problems,
            [ArgumentProblem::warning(
                "ATTENTION!\nThis build uses unsafe internal compiler arguments:\n\n\
                 -XXLanguage:-ErrorAboutDataClassCopyVisibilityChange\n\n\
                 This mode is not recommended for production use,\n\
                 as no stability/compatibility guarantees are given on\n\
                 compiler or generated code. Use it at your own risk!\n"
                    .to_string()
            )]
        );
    }

    #[test]
    fn accepted_levels_and_no_option_default_follow_the_selected_kotlinc_release() {
        let no_option = parse_args(&["-Xkotlin-reference-version=2.4.21", "f.kt"]);
        assert!(no_option.errors.is_empty(), "{:?}", no_option.errors);
        assert_eq!(
            no_option.language_settings.language_version,
            LanguageVersion::V2_4
        );
        assert_eq!(
            no_option.language_settings.api_version,
            LanguageVersion::V2_4
        );

        let unknown = parse_args(&[
            "-Xkotlin-reference-version=2.4.21",
            "-language-version",
            "2.7",
            "f.kt",
        ]);
        assert_eq!(
            unknown.errors,
            ["unknown language version: 2.7\nSupported language versions: 2.0 (deprecated), 2.1 (deprecated), 2.2, 2.3, 2.4, 2.5 (experimental), 2.6 (experimental)".to_owned()]
        );

        let current_release = parse_args(&[
            "-Xkotlin-reference-version=2.4.21",
            "-language-version",
            "2.6",
            "f.kt",
        ]);
        assert!(
            current_release.errors.is_empty(),
            "{:?}",
            current_release.errors
        );
        assert_eq!(
            current_release.language_settings.language_version,
            LanguageVersion::V2_6
        );
    }

    #[test]
    fn version_status_warnings_match_kotlinc() {
        for (release, deprecated, replacement, experimental, stable) in [
            (KotlinVersion::V2_4_21, "2.0", "2.2", "2.5", "2.4"),
            (KotlinVersion::V2_5_0, "2.2", "2.3", "2.6", "2.5"),
        ] {
            if !KotlinVersion::supported().contains(&release) {
                continue;
            }
            let reference = format!("-Xkotlin-reference-version={release}");
            let language = parse_args(&[&reference, "-language-version", deprecated, "f.kt"]);
            assert!(language.errors.is_empty(), "{:?}", language.errors);
            assert_eq!(
                language.warnings,
                [CliWarning {
                    name: Some(krusty::diag::names::DEPRECATED_LANGUAGE_VERSION),
                    leveled: true,
                    message: format!(
                        "Language version {deprecated} is deprecated and its support will be removed in a future version of Kotlin. Update the version to {replacement}."
                    ),
                }]
            );
            let api = parse_args(&[
                &reference,
                "-language-version",
                experimental,
                "-api-version",
                deprecated,
                "f.kt",
            ]);
            assert!(api.errors.is_empty(), "{:?}", api.errors);
            assert_eq!(
                api.warnings,
                [
                    CliWarning {
                        name: Some(krusty::diag::names::DEPRECATED_LANGUAGE_VERSION),
                        leveled: true,
                        message: format!(
                            "API version {deprecated} is deprecated and its support will be removed in a future version of Kotlin. Update the version to {replacement}."
                        ),
                    },
                    CliWarning {
                        name: Some(krusty::diag::names::EXPERIMENTAL_LANGUAGE_VERSION),
                        leveled: true,
                        message: format!(
                            "Language version {experimental} is experimental, there are no backwards compatibility guarantees for new language and library features. Use the stable version {stable} instead."
                        ),
                    },
                ]
            );
        }
    }

    #[test]
    fn suppress_version_warnings_drops_only_version_status_warnings() {
        let suppressed = parse_args(&[
            "-Xkotlin-reference-version=2.4.21",
            "-language-version",
            "2.0",
            "-api-version",
            "2.0",
            "-Xsuppress-version-warnings",
            "f.kt",
        ]);
        assert!(suppressed.errors.is_empty(), "{:?}", suppressed.errors);
        assert!(suppressed.ignored.is_empty(), "{:?}", suppressed.ignored);
        assert!(suppressed.warnings.is_empty(), "{:?}", suppressed.warnings);

        let experimental = parse_args(&[
            "-language-version",
            "2.6",
            "-Xsuppress-version-warnings",
            "-Xkotlin-reference-version=2.4.21",
            "f.kt",
        ]);
        assert!(
            experimental.warnings.is_empty(),
            "{:?}",
            experimental.warnings
        );

        let redundant = parse_args(&[
            "-Xkotlin-reference-version=2.4.21",
            "-language-version",
            "2.4",
            "-Xsuppress-version-warnings",
            "-Xcontext-parameters",
            "f.kt",
        ]);
        assert_eq!(
            redundant.warnings,
            [CliWarning {
                name: Some(krusty::diag::names::REDUNDANT_CLI_ARG),
                leveled: true,
                message: "The argument '-Xcontext-parameters' is redundant for the current language version 2.4.".to_string(),
            }]
        );
    }

    /// Warning policy is keyed by stable diagnostic identity. Unknown and repeated names are
    /// rejected instead of being retained as inert strings that the compiler cannot honor.
    /// kotlinc 2.4.21 names the `-progressive` and pre-release warnings `COMPILER_ARGUMENTS_WARNING`
    /// and accepts a level for that name. The level reaches the `-progressive` warning (`disabled`
    /// removes it, `error` fails with it) and not the pre-release one, which kotlinc reports before
    /// reading the levels (measured). krusty refuses a `-progressive` build below the latest
    /// language version, so the warning's policy is asserted here rather than end to end.
    #[test]
    fn compiler_arguments_warning_levels_reach_only_the_progressive_warning() {
        for level in ["error", "warning", "disabled"] {
            let flag = format!("-Xwarning-level=COMPILER_ARGUMENTS_WARNING:{level}");
            let parsed = parse_args(&[&flag, "f.kt"]);
            assert_eq!(parsed.errors, Vec::<String>::new(), "{flag}");
        }
        let stable = LanguageVersion::default_for(krusty::kotlin_version::environment_release());
        let progressive =
            parse_args(&["-progressive", "-language-version", "2.3", "f.kt"]).warnings;
        assert_eq!(
            progressive,
            [CliWarning {
                name: Some(krusty::diag::names::COMPILER_ARGUMENTS_WARNING),
                leveled: true,
                message: format!(
                    "'-progressive' is meaningful only for the latest language version ({stable}), \
                     while this build uses 2.3\nCompiler behavior in such mode is undefined; \
                     consider moving to the latest stable version or turning off progressive mode."
                ),
            }]
        );
        assert_eq!(
            progressive[0].level_name(),
            Some(krusty::diag::names::COMPILER_ARGUMENTS_WARNING)
        );
        let pre_release = parse_args(&[
            "-Xkotlin-reference-version=2.4.21",
            "-XXLanguage:+CompanionBlocksAndExtensions",
            "f.kt",
        ])
        .warnings;
        assert_eq!(
            pre_release,
            [CliWarning {
                name: Some(krusty::diag::names::COMPILER_ARGUMENTS_WARNING),
                leveled: false,
                message: "Following manually enabled features will force generation of \
                          pre-release binaries: CompanionBlocksAndExtensions"
                    .to_string(),
            }]
        );
        assert_eq!(pre_release[0].level_name(), None);
    }

    /// Every warning krusty reports under a kotlinc name accepts a level, as in kotlinc.
    #[test]
    fn every_named_warning_accepts_a_level() {
        for name in [
            "COMPILER_ARGUMENTS_WARNING",
            "DEPRECATED_MODIFIER_FOR_TARGET",
            "MISSING_DEPENDENCY_SUPERCLASS_WARNING",
            "NO_EXPLICIT_RETURN_TYPE_IN_API_MODE_WARNING",
            "NO_EXPLICIT_VISIBILITY_IN_API_MODE_WARNING",
            "OPT_IN_REQUIREMENT_MARKER_IS_UNRESOLVED",
            "OPT_IN_USAGE",
            "REDUNDANT_ANNOTATION",
            "UNSUPPORTED_ARRAY_OF_NOTHING_IN_CLASS_LITERAL_LHS",
        ] {
            let flag = format!("-Xwarning-level={name}:disabled");
            let parsed = parse_args(&[&flag, "f.kt"]);
            assert_eq!(parsed.errors, Vec::<String>::new(), "{flag}");
            assert_eq!(
                parsed
                    .warning_policy
                    .configured_level(krusty::diag::DiagnosticName::parse(name).unwrap()),
                Some(WarningLevel::Disabled),
                "{flag}"
            );
        }
    }

    #[test]
    fn warning_level_configures_named_diagnostics() {
        for (severity, expected) in [
            ("error", WarningLevel::Error),
            ("warning", WarningLevel::Warning),
            ("disabled", WarningLevel::Disabled),
        ] {
            let flag = format!("-Xwarning-level=REDUNDANT_CLI_ARG:{severity}");
            let parsed = parse_args(&[&flag, "f.kt"]);
            assert!(parsed.errors.is_empty(), "{flag}: {:?}", parsed.errors);
            assert!(parsed.ignored.is_empty(), "{flag}: {:?}", parsed.ignored);
            assert_eq!(
                parsed
                    .warning_policy
                    .configured_level(krusty::diag::names::REDUNDANT_CLI_ARG),
                Some(expected),
                "{flag}"
            );
            assert_eq!(parsed.sources, vec!["f.kt".to_string()]);
        }

        let parsed = parse_args(&[
            "-Xwarning-level=NO_SUCH_DIAGNOSTIC:error",
            "-Xwarning-level=REDUNDANT_CLI_ARG:disabled",
            "f.kt",
        ]);
        assert_eq!(
            parsed.errors,
            ["warning with name \"NO_SUCH_DIAGNOSTIC\" does not exist".to_string()]
        );
        assert_eq!(
            parsed
                .warning_policy
                .configured_level(krusty::diag::names::REDUNDANT_CLI_ARG),
            Some(WarningLevel::Disabled)
        );

        for (bad, severity) in [
            ("-Xwarning-level=REDUNDANT_CLI_ARG:loud", "loud"),
            // kotlinc's spellings are case-sensitive.
            ("-Xwarning-level=REDUNDANT_CLI_ARG:DISABLED", "DISABLED"),
            ("-Xwarning-level=REDUNDANT_CLI_ARG:Warning", "Warning"),
            ("-Xwarning-level=REDUNDANT_CLI_ARG:", ""),
        ] {
            let parsed = parse_args(&[bad, "f.kt"]);
            assert_eq!(
                parsed.errors,
                [format!(
                    "invalid severity '{severity}' in -Xwarning-level=REDUNDANT_CLI_ARG:{severity}; \
                     supported severities: error, warning, disabled"
                )],
                "{bad}"
            );
            assert!(parsed.ignored.is_empty(), "{bad}: {:?}", parsed.ignored);
        }

        let parsed = parse_args(&["-Xwarning-level=REDUNDANT_CLI_ARG", "f.kt"]);
        assert_eq!(
            parsed.errors,
            [
                "invalid value 'REDUNDANT_CLI_ARG' for -Xwarning-level: expected \
             <NAME>:<error|warning|disabled>"
                    .to_string()
            ]
        );
        let parsed = parse_args(&["-Xwarning-level=:disabled", "f.kt"]);
        assert_eq!(
            parsed.errors,
            ["warning with name \"\" does not exist".to_string()]
        );

        let parsed = parse_args(&[
            "-Xwarning-level=REDUNDANT_CLI_ARG:error",
            "-Xwarning-level=REDUNDANT_CLI_ARG:disabled",
            "f.kt",
        ]);
        assert_eq!(
            parsed.errors,
            ["warning with name \"REDUNDANT_CLI_ARG\" has already been configured".to_string()]
        );
        assert_eq!(
            parsed
                .warning_policy
                .configured_level(krusty::diag::names::REDUNDANT_CLI_ARG),
            Some(WarningLevel::Error),
            "a rejected duplicate must not mutate the first configuration"
        );
    }

    #[test]
    fn warning_level_accepts_the_selected_releases_migration_warnings() {
        const NAMES: &[(&str, krusty::diag::DiagnosticName)] = &[
            (
                "DEPRECATION_ERROR_MIGRATION_PERIOD_WARNING",
                krusty::diag::names::DEPRECATION_ERROR_MIGRATION_PERIOD_WARNING,
            ),
            (
                "VALUE_CLASS_CANNOT_BE_RECURSIVE_VIA_TYPE_PARAMETERS_WARNING",
                krusty::diag::names::VALUE_CLASS_CANNOT_BE_RECURSIVE_VIA_TYPE_PARAMETERS_WARNING,
            ),
            (
                "PARENTHESIZED_PACKAGE_QUALIFIER_WARNING",
                krusty::diag::names::PARENTHESIZED_PACKAGE_QUALIFIER_WARNING,
            ),
            (
                "TYPE_ARGUMENTS_NOT_ALLOWED_IN_PACKAGE_QUALIFIER_WARNING",
                krusty::diag::names::TYPE_ARGUMENTS_NOT_ALLOWED_IN_PACKAGE_QUALIFIER_WARNING,
            ),
        ];
        for &(name, identity) in NAMES {
            for (level, expected) in [
                ("disabled", WarningLevel::Disabled),
                ("warning", WarningLevel::Warning),
                ("error", WarningLevel::Error),
            ] {
                let parsed = parse_args(&[
                    "-Xkotlin-reference-version=2.4.21",
                    &format!("-Xwarning-level={name}:{level}"),
                    "f.kt",
                ]);
                assert_eq!(parsed.errors, Vec::<String>::new(), "{name}: {level}");
                assert_eq!(
                    parsed.warning_policy.configured_level(identity),
                    Some(expected),
                    "{name}: {level}"
                );
            }
        }
    }

    #[test]
    fn redundant_language_feature_argument_has_a_named_warning() {
        let parsed = parse_args(&["-language-version", "2.4", "-Xcontext-parameters", "f.kt"]);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert_eq!(
            parsed.warnings,
            [CliWarning {
                name: Some(krusty::diag::names::REDUNDANT_CLI_ARG),
                leveled: true,
                message: "The argument '-Xcontext-parameters' is redundant for the current language version 2.4.".to_string(),
            }]
        );
    }

    #[test]
    fn nested_type_aliases_flag_is_redundant_on_2_4() {
        let parsed = parse_args(&["-language-version", "2.4", "-Xnested-type-aliases", "f.kt"]);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        assert_eq!(
            parsed.warnings,
            [CliWarning {
                name: Some(krusty::diag::names::REDUNDANT_CLI_ARG),
                leveled: true,
                message: "The argument '-Xnested-type-aliases' is redundant for the current language version 2.4.".to_string(),
            }]
        );
    }

    /// `-Xexplicit-api` selects diagnostics rather than a language feature: no mode is redundant,
    /// the last one wins, and an unknown mode is kotlinc's error.
    #[test]
    fn explicit_api_mode_selects_its_checks() {
        let features = |arguments: &[&str]| {
            let parsed = parse_args(arguments);
            assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
            assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
            assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
            let features = parsed.language_settings.features;
            (
                features.has("ExplicitApiStrict"),
                features.has("ExplicitApiWarning"),
            )
        };
        assert_eq!(features(&["-Xexplicit-api=strict", "f.kt"]), (true, false));
        assert_eq!(features(&["-Xexplicit-api=warning", "f.kt"]), (false, true));
        assert_eq!(
            features(&["-Xexplicit-api=disable", "f.kt"]),
            (false, false)
        );
        assert_eq!(
            features(&["-Xexplicit-api=strict", "-Xexplicit-api=disable", "f.kt"]),
            (false, false)
        );
        assert_eq!(
            parse_args(&["-Xexplicit-api=bogus", "f.kt"]).errors,
            [
                "unknown value for parameter -Xexplicit-api: 'bogus'. Value should be one of \
              {disable, strict, warning}"
            ]
        );
    }

    /// `-Xreturn-value-checker` selects kotlinc's mode; `default`, which leaves the language
    /// version to decide, exists only in the releases that have it, and anything else is refused
    /// with kotlinc's wording.
    #[test]
    fn return_value_checker_takes_kotlincs_modes() {
        for mode in ["check", "full", "disable"] {
            let options = parse_args(&[&format!("-Xreturn-value-checker={mode}"), "f.kt"]);
            assert_eq!(options.errors, Vec::<String>::new(), "{mode}");
            assert_eq!(options.return_value_checker.as_deref(), Some(mode));
        }
        for release in KotlinVersion::supported() {
            let options = parse_args(&[
                &format!("-Xkotlin-reference-version={release}"),
                "-Xreturn-value-checker=default",
                "f.kt",
            ]);
            if krusty::kotlin_version::ReferenceProfile::of_release(release)
                .has(krusty::kotlin_version::Quirk::ReturnValueCheckerHasNoDefaultMode)
            {
                assert_eq!(
                    options.errors,
                    [
                        "unknown value for parameter -Xreturn-value-checker: 'default'. Value \
                         should be one of {disable, check, full}"
                    ],
                    "{release}"
                );
                assert_eq!(options.return_value_checker, None, "{release}");
            } else {
                assert_eq!(options.errors, Vec::<String>::new(), "{release}");
                assert_eq!(options.return_value_checker.as_deref(), Some("default"));
            }
        }
        assert_eq!(
            parse_args(&["-Xreturn-value-checker=bogus", "f.kt"]).errors,
            [
                "unknown value for parameter -Xreturn-value-checker: 'bogus'. Value should be \
                 one of {disable, check, full}"
            ]
        );
    }

    /// `-Werror` and `-nowarn` are one global policy. Promotion wins when both are present,
    /// independent of argument order; named levels remain explicit overrides.
    #[test]
    fn global_warning_flags_configure_one_policy() {
        let parsed = parse_args(&["-Werror", "f.kt"]);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        assert_eq!(
            parsed.warning_policy.compiler_disposition(None),
            WarningDisposition::WarningAndFail
        );
        assert_eq!(parsed.sources, vec!["f.kt".to_string()]);

        let parsed = parse_args(&["-nowarn", "f.kt"]);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        assert_eq!(
            parsed.warning_policy.compiler_disposition(None),
            WarningDisposition::Disabled
        );

        for arguments in [
            ["-Werror", "-nowarn", "f.kt"],
            ["-nowarn", "-Werror", "f.kt"],
        ] {
            let parsed = parse_args(&arguments);
            assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
            assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
            assert_eq!(
                parsed.warning_policy.compiler_disposition(None),
                WarningDisposition::WarningAndFail,
                "{arguments:?}"
            );
        }
    }

    /// `-opt-in` accepts markers in both spellings, repeated and comma-separated.
    #[test]
    fn opt_in_accepts_every_spelling() {
        let parsed = parse_args(&[
            "-opt-in=a.B,c.D",
            "-opt-in",
            "e.F",
            "-opt-in=kotlin.contracts.ExperimentalContracts",
            "f.kt",
        ]);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(
            parsed
                .language_settings
                .features
                .opted_in()
                .collect::<Vec<_>>(),
            [
                "a.B",
                "c.D",
                "e.F",
                "kotlin.contracts.ExperimentalContracts"
            ]
        );
    }

    /// kotlinc warns about any `-X` flag its JVM compiler does not declare (`-Xwasm-kclass-fqn`
    /// belongs to the Wasm compiler) and compiles as if it were absent. The flag is therefore not
    /// `ignored` (the worker refuses requests with ignored options) nor an error.
    #[test]
    fn an_undeclared_advanced_flag_is_warned_not_ignored() {
        let parsed = parse_args(&["-Xwasm-kclass-fqn", "f.kt"]);
        assert!(parsed.ignored.is_empty(), "{:?}", parsed.ignored);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(
            parsed.argument_errors.is_empty(),
            "{:?}",
            parsed.argument_errors
        );
        assert_eq!(
            parsed.argument_warnings,
            vec!["Flag is not supported by this version of the compiler: -Xwasm-kclass-fqn"]
        );
        assert_eq!(parsed.sources, vec!["f.kt".to_string()]);
    }

    #[test]
    fn jvm_target_sets_class_major_version() {
        let stable = KotlinVersion::new(2, 4, 21);
        assert_eq!(jvm_target_to_major("1.8", stable), Ok(52));
        assert_eq!(jvm_target_to_major("9", stable), Ok(53));
        assert_eq!(jvm_target_to_major("21", stable), Ok(65));
        assert_eq!(jvm_target_to_major("26", stable), Ok(70));
        assert_eq!(
            jvm_target_to_major("27", stable),
            Err(
                "unknown JVM target version: 27\nSupported versions: 1.8, 9, 10, 11, 12, 13, \
                 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26"
                    .to_string()
            )
        );
        // kotlinc 2.5 accepts targets 27 and 28, and lists them among the supported versions.
        let next = KotlinVersion::new(2, 5, 0);
        assert_eq!(jvm_target_to_major("28", next), Ok(72));
        assert_eq!(
            jvm_target_to_major("29", next),
            Err(
                "unknown JVM target version: 29\nSupported versions: 1.8, 9, 10, 11, 12, 13, \
                 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28"
                    .to_string()
            )
        );

        // The parsed option carries the mapped major.
        let o = parse_args(&["-jvm-target", "25", "f.kt"]);
        assert_eq!(o.jvm_target_major, Some(69));
        assert_eq!(o.sources, vec!["f.kt".to_string()]);
    }

    #[test]
    fn java_parameters_is_an_active_backend_option() {
        let options = parse_args(&["-java-parameters", "f.kt"]);
        assert!(options.java_parameters);
        assert!(options.ignored.is_empty(), "{:?}", options.ignored);
        assert_eq!(options.sources, vec!["f.kt".to_string()]);
    }

    #[test]
    fn jdk_home_and_no_jdk_flags() {
        let o = parse_args(&["-jdk-home", "/opt/jdk", "f.kt"]);
        assert_eq!(o.jdk_home, Some(PathBuf::from("/opt/jdk")));
        assert!(!o.no_jdk);
        assert_eq!(o.sources, vec!["f.kt".to_string()]); // value consumed, not a source
        let o = parse_args(&["-no-jdk", "f.kt"]);
        assert!(o.no_jdk);
        // `-no-jdk` suppresses the JDK even with a `-jdk-home`; effective cp adds nothing.
        let o = parse_args(&["-no-stdlib", "-no-jdk", "-jdk-home", "/opt/jdk", "f.kt"]);
        assert_eq!(o.effective_classpath().unwrap(), o.classpath);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("krusty_cp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn empty_jar(path: &std::path::Path) {
        // The smallest valid zip: an end-of-central-directory record and nothing else.
        std::fs::write(path, b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0").unwrap();
    }

    #[test]
    fn a_missing_classpath_entry_is_a_warning_in_kotlinc_words() {
        let problems = classpath_entry_problems(&[PathBuf::from("/definitely/not/there.jar")]);
        assert_eq!(
            problems,
            vec![ClasspathEntryProblem::Missing(PathBuf::from(
                "/definitely/not/there.jar"
            ))]
        );
        assert_eq!(
            problems[0].to_string(),
            "warning: classpath entry points to a non-existent location: /definitely/not/there.jar"
        );
    }

    #[test]
    fn a_jar_that_cannot_be_opened_is_a_warning() {
        let dir = scratch("truncated");
        let jar = dir.join("core.jar");
        std::fs::write(&jar, b"PK\x03\x04 not really a zip").unwrap();
        let problems = classpath_entry_problems(std::slice::from_ref(&jar));
        assert_eq!(
            problems,
            vec![ClasspathEntryProblem::Unreadable {
                path: jar.clone(),
                reason: "not a readable archive (invalid Zip archive: Could not find EOCD)"
                    .to_string(),
            }]
        );
        // kotlinc warns (`WARN: Error while reading zip file`) and continues; so does krusty.
        assert_eq!(
            problems[0].to_string(),
            format!(
                "warning: cannot read classpath entry {}: not a readable archive \
                 (invalid Zip archive: Could not find EOCD)",
                jar.display()
            )
        );
    }

    #[test]
    fn readable_entries_of_every_kind_raise_nothing() {
        let dir = scratch("fine");
        let jar = dir.join("ok.jar");
        empty_jar(&jar);
        let classes = dir.join("classes");
        std::fs::create_dir_all(&classes).unwrap();
        // A jimage or any non-archive file is read by the classpath reader itself; only that it
        // opens is checked here.
        let modules = dir.join("modules");
        std::fs::write(&modules, b"JIMAGE").unwrap();
        assert_eq!(
            classpath_entry_problems(&[jar, classes, modules]),
            Vec::<ClasspathEntryProblem>::new()
        );
    }

    #[test]
    fn effective_classpath_ignores_a_missing_jdk_home() {
        // A non-existent `-jdk-home` contributes nothing (a bad env must not break an explicit cp).
        let o = parse_args(&[
            "-no-stdlib",
            "-jdk-home",
            "/definitely/not/a/jdk",
            "-cp",
            "a.jar",
            "f.kt",
        ]);
        assert_eq!(
            o.effective_classpath().unwrap(),
            vec![PathBuf::from("a.jar")]
        );
    }

    #[test]
    fn effective_classpath_uses_the_shared_jvm_input_inventory_for_the_jdk() {
        let root = scratch("jdk_inventory");
        std::fs::create_dir_all(root.join("lib")).unwrap();
        let modules = root.join("lib/modules");
        std::fs::write(&modules, b"JIMAGE").unwrap();

        let options = parse_args(&[
            "-no-stdlib",
            "-jdk-home",
            root.to_str().expect("UTF-8 scratch path"),
            "f.kt",
        ]);
        let actual = options.effective_classpath().unwrap();
        let inventory =
            JvmCompilationInputInventory::from_explicit_classpath_and_jdk(&[], Some(&root));
        assert_eq!(actual, vec![modules]);
        assert_eq!(
            actual,
            inventory.effective_classpath(),
            "the CLI must pass exactly the inventory's selected classpath roots"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// A JDK 8 home has no `lib/modules`; its bootclasspath is `jre/lib/rt.jar`. The CLI must
    /// still route through the shared inventory so its selection and the provider's agree.
    #[test]
    fn effective_classpath_falls_back_to_a_jdk8_rt_jar() {
        let root = scratch("jdk8_inventory");
        std::fs::create_dir_all(root.join("jre/lib")).unwrap();
        let rt_jar = root.join("jre/lib/rt.jar");
        empty_jar(&rt_jar);

        let options = parse_args(&[
            "-no-stdlib",
            "-jdk-home",
            root.to_str().expect("UTF-8 scratch path"),
            "f.kt",
        ]);
        let actual = options.effective_classpath().unwrap();
        let inventory =
            JvmCompilationInputInventory::from_explicit_classpath_and_jdk(&[], Some(&root));
        assert_eq!(actual, vec![rt_jar]);
        assert_eq!(
            actual,
            inventory.effective_classpath(),
            "the CLI must pass exactly the inventory's selected classpath roots"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn effective_classpath_adds_stdlib_unless_disabled() {
        let with_stdlib = parse_args(&["-no-reflect", "-no-jdk", "f.kt"])
            .effective_classpath()
            .expect("test toolchain must provide stdlib");
        let stdlib = krusty::jvm::kotlin_stdlib_jar().expect("test toolchain must provide stdlib");
        assert!(with_stdlib.contains(&stdlib));
        assert!(parse_args(&["-no-stdlib", "-no-jdk", "f.kt"])
            .effective_classpath()
            .unwrap()
            .is_empty());
    }

    /// Plugin switches are read in kotlinc's syntax, never reported as ignored, and `-P` consumes its
    /// value rather than leaving it to be read as a source file.
    #[test]
    fn plugin_switches_are_read_not_ignored() {
        let parsed = parse_args(&[
            "-Xplugin=/k/a.jar,/k/b.jar",
            "-P",
            "plugin:org.example.widget:annotation=p.Open",
            "-Xplugin=/k/c.jar",
            "f.kt",
        ]);
        assert_eq!(parsed.ignored, Vec::<String>::new());
        assert_eq!(parsed.errors, Vec::<String>::new());
        assert_eq!(parsed.sources, vec!["f.kt".to_string()]);
        assert_eq!(
            parsed.plugins.plugin_jars,
            vec!["/k/a.jar", "/k/b.jar", "/k/c.jar"]
        );
        assert_eq!(
            parsed.plugins.options,
            vec![krusty::plugins::cli::PluginOption {
                id: "org.example.widget".to_string(),
                key: "annotation".to_string(),
                value: "p.Open".to_string(),
            }]
        );
    }

    /// A plugin switch kotlinc rejects fails the invocation instead of compiling without the plugin.
    #[test]
    fn malformed_plugin_switches_are_errors() {
        let parsed = parse_args(&["-P", "annotation=p.Open", "f.kt"]);
        assert_eq!(
            parsed.errors,
            vec!["wrong plugin option format: annotation=p.Open, should be \
                 plugin:<pluginId>:<optionName>=<value>"
                .to_string()]
        );
        assert_eq!(parsed.sources, vec!["f.kt".to_string()]);

        let parsed = parse_args(&["-Xplugin=/k/a.jar", "-Xcompiler-plugin=/k/b.jar", "f.kt"]);
        assert_eq!(
            parsed.errors,
            vec![
                "mixing legacy and modern plugin arguments is prohibited. Please use only one \
                 syntax"
                    .to_string()
            ]
        );
    }

    /// A jar named `name` declaring `registrars` in `service` (a `META-INF/services` file name).
    fn jar_declaring(
        dir: &std::path::Path,
        name: &str,
        service: &str,
        registrars: &[&str],
    ) -> String {
        use std::io::Write;
        let jar = dir.join(name);
        let mut archive = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        archive
            .start_file(
                format!("META-INF/services/{service}"),
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        archive.write_all(registrars.join("\n").as_bytes()).unwrap();
        archive.finish().unwrap();
        jar.display().to_string()
    }

    const REGISTRAR_SERVICE: &str = "org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar";

    /// A jar declaring the registrar of the builtin extension `plugin_id`, as the registry records it.
    fn builtin_plugin_jar(dir: &std::path::Path, name: &str, plugin_id: &str) -> String {
        let registry = krusty::plugins::registry::PluginRegistry::with_builtins();
        let extension = registry
            .extensions()
            .iter()
            .find(|extension| extension.plugin_id == plugin_id)
            .unwrap();
        jar_declaring(dir, name, REGISTRAR_SERVICE, &[extension.registrar])
    }

    #[test]
    fn no_plugin_requested_runs_no_native_pass() {
        let resolution = parse_args(&["f.kt"]).resolve_plugins(&[]);
        assert!(resolution.native.is_empty());
        assert_eq!(resolution.notes, Vec::<String>::new());
        assert_eq!(resolution.errors, Vec::<String>::new());
    }

    #[test]
    fn the_serialization_plugin_resolves_to_the_native_pass_with_a_note() {
        let dir = scratch("serialization_plugin");
        let jar = builtin_plugin_jar(
            &dir,
            "serialization-plugin.jar",
            krusty::plugins::cli::SERIALIZATION_PLUGIN_ID,
        );
        let resolution = parse_args(&[&format!("-Xplugin={jar}"), "f.kt"]).resolve_plugins(&[]);
        assert_eq!(
            resolution.native.plugin_ids(),
            vec![krusty::plugins::cli::SERIALIZATION_PLUGIN_ID]
        );
        assert_eq!(
            resolution.notes,
            vec![PluginDiagnostic::NativeSubstitution {
                plugin_id: krusty::plugins::cli::SERIALIZATION_PLUGIN_ID.to_string(),
                jar: Some(jar),
            }
            .message()]
        );
        assert_eq!(resolution.errors, Vec::<String>::new());
    }

    /// The command line runs no codegen host: a KSP request would otherwise be reported "hosted"
    /// while its generated sources silently never appear.
    #[test]
    fn a_codegen_host_plugin_is_an_error_on_the_command_line() {
        let dir = scratch("ksp_plugin");
        let jar = builtin_plugin_jar(&dir, "ksp.jar", krusty::plugins::cli::KSP_PLUGIN_ID);
        let resolution = parse_args(&[&format!("-Xplugin={jar}"), "f.kt"]).resolve_plugins(&[]);
        assert!(resolution.native.is_empty());
        assert_eq!(resolution.notes, Vec::<String>::new());
        assert_eq!(
            resolution.errors,
            vec![PluginDiagnostic::HostUnavailable {
                plugin_id: krusty::plugins::cli::KSP_PLUGIN_ID.to_string(),
            }
            .message()]
        );
    }

    #[test]
    fn an_unknown_plugin_and_a_missing_jar_are_errors() {
        let dir = scratch("unknown_plugin");
        let jar = jar_declaring(
            &dir,
            "widget-plugin.jar",
            REGISTRAR_SERVICE,
            &["org.example.widget.WidgetRegistrar"],
        );
        let resolution = parse_args(&[&format!("-Xplugin={jar}"), "f.kt"]).resolve_plugins(&[]);
        assert_eq!(
            resolution.errors,
            vec![PluginDiagnostic::Unsupported { plugin: jar }.message()]
        );

        let missing = dir.join("absent-plugin.jar").display().to_string();
        let resolution =
            parse_args(&[&format!("-Xcompiler-plugin={missing}"), "f.kt"]).resolve_plugins(&[]);
        assert_eq!(
            resolution.errors,
            vec![format!("no plugins found in given classpath: {missing}")]
        );
    }

    #[test]
    fn version_and_help() {
        assert!(parse_args(&["-version"]).print_version);
        assert!(parse_args(&["-help"]).print_help);
    }

    #[test]
    fn default_module_name_is_main() {
        assert_eq!(parse_args(&["f.kt"]).module_name, "main");
    }

    #[test]
    fn module_ir_host_resolution_forwards_unknown_jars_and_validates_errors() {
        let dir = scratch("hosted_plugin_cli");
        let jar = jar_declaring(
            &dir,
            "widget-plugin.jar",
            REGISTRAR_SERVICE,
            &["org.example.widget.WidgetRegistrar"],
        );
        let resolution = parse_args(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:org.example.widget:mode=strict",
            "f.kt",
        ])
        .resolve_plugins_with_module_ir_host(&[]);
        assert!(resolution.errors.is_empty(), "{:?}", resolution.errors);
        assert_eq!(resolution.hosted_jars.len(), 1);
        assert_eq!(resolution.hosted_jars[0].jar, jar);
        assert_eq!(
            resolution.hosted_jars[0].registrars,
            vec!["org.example.widget.WidgetRegistrar"]
        );
        assert_eq!(
            resolution.hosted_options,
            vec!["plugin:org.example.widget:mode=strict"]
        );
        assert_eq!(
            resolution.notes,
            vec![PluginDiagnostic::HostedModuleIr { jar }.message()]
        );

        let junk = dir.join("not-a-jar.jar");
        std::fs::write(&junk, b"junk").unwrap();
        let junk_str = junk.display().to_string();
        let junk_res = parse_args(&[&format!("-Xplugin={junk_str}"), "f.kt"])
            .resolve_plugins_with_module_ir_host(&[]);
        assert!(junk_res.hosted_jars.is_empty());
        assert_eq!(
            junk_res.errors,
            vec![PluginDiagnostic::Unsupported { plugin: junk_str }.message()]
        );

        let ksp = builtin_plugin_jar(&dir, "ksp.jar", krusty::plugins::cli::KSP_PLUGIN_ID);
        let ksp_res = parse_args(&[&format!("-Xplugin={ksp}"), "f.kt"])
            .resolve_plugins_with_module_ir_host(&[]);
        assert_eq!(
            ksp_res.errors,
            vec![PluginDiagnostic::HostUnavailable {
                plugin_id: krusty::plugins::cli::KSP_PLUGIN_ID.to_string(),
            }
            .message()]
        );

        let orphan_opt = parse_args(&["-P", "plugin:org.example.widget:mode=strict", "f.kt"])
            .resolve_plugins_with_module_ir_host(&[]);
        assert_eq!(
            orphan_opt.errors,
            vec![PluginDiagnostic::Unsupported {
                plugin: "plugin id 'org.example.widget'".to_string(),
            }
            .message()]
        );
    }
}
