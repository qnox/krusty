//! Whole-project parity scanning: analyze every module of a real worktree and report, per module,
//! what krusty's front end says about it.
//!
//! This is the measurement half of "can krusty build project X". It deliberately reuses the LANGUAGE
//! SERVER's analysis shape rather than the batch CLI, because a repository like intellij-community is
//! mixed Java/Kotlin with no prebuilt module outputs: the only configuration in which its Kotlin
//! resolves at all is the editor one — module classpath jars, Java sources as stubs, and dependency
//! modules' sources inlined as inferred (unchecked) inputs.
//!
//! The scan is split in two so a repository with thousands of modules stays affordable:
//!   * [`plan_modules`] turns the resolved project model into one self-contained [`ModulePlan`] per
//!     module. It is pure (the file lister is injected), so the module/dependency/exclusion rules are
//!     unit-testable without a worktree.
//!   * [`run_plan`] analyzes ONE plan in the current process. The driver runs it in a child process
//!     per module, which buys parallelism across modules (the analysis graph is `Rc`-based and single
//!     threaded) and containment: a module that panics, hangs, or exhausts memory costs one module of
//!     the scan instead of the whole run.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use krusty::features::LangFeatures;
use krusty::jvm::classpath::Classpath;
use krusty::jvm::jvm_libraries::JvmLibraries;
use krusty::source::{SourceInput, SourceKind};

use crate::project::model::{ProjectModel, SourceRootKind};

/// How much of a module's dependency graph is inlined as inferred sources.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DependencyDepth {
    /// Nothing that was built. A JPS dependency whose class-output directory is absent still
    /// contributes its sources: there is no jar to compile against.
    None,
    /// The module's declared dependencies (JPS export expansion already applied by the provider).
    #[default]
    Direct,
    /// The transitive closure of declared dependencies.
    All,
}

impl DependencyDepth {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "direct" => Some(Self::Direct),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// Everything one module's analysis needs, resolved to absolute paths.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModulePlan {
    pub module: String,
    /// The module's own Kotlin sources — the files whose diagnostics are reported.
    pub checked: Vec<PathBuf>,
    /// Dependency Kotlin sources, analyzed for their signatures but not reported on.
    pub inferred: Vec<PathBuf>,
    /// Java sources (own and dependency) fed to the classpath as lenient stubs.
    pub java: Vec<PathBuf>,
    pub classpath: Vec<PathBuf>,
    /// `-XXLanguage:+Foo` style toggles from the module's compiler configuration.
    pub language_features: Vec<String>,
    /// Set when dependency sources were dropped to stay inside the plan's budget. A truncated plan
    /// can report unresolved references that a complete one would resolve, so the scan reports it
    /// rather than silently counting those as gaps.
    #[serde(default)]
    pub truncated: bool,
}

/// What a scan records for one module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModuleReport {
    pub module: String,
    pub checked_files: usize,
    pub inferred_files: usize,
    pub java_files: usize,
    pub classpath_entries: usize,
    pub elapsed_ms: u64,
    /// Microseconds the frontend spent parsing this module's sources. `None` on a record that did
    /// not time it (a failure row, or one written before the split).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_us: Option<u64>,
    /// Microseconds of the same analysis that were not parsing: header collection, signature
    /// solving and body checking, which is what produces the type information.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_info_us: Option<u64>,
    /// `ok` when no error-severity diagnostic was produced.
    pub status: String,
    /// Mirrors [`ModulePlan::truncated`] into the record the harness aggregates.
    #[serde(default)]
    pub truncated: bool,
    /// Files whose text could not be read (missing, or not UTF-8). They analyzed as empty, so they
    /// contribute no diagnostics — a module reporting these is measuring less than it claims.
    #[serde(default)]
    pub unreadable_files: usize,
    #[serde(default)]
    pub unreadable_checked_files: usize,
    /// File-stem declaration names actually present in this module's checked/inferred/Java inputs.
    /// The aggregator uses this to keep its project-declaration heuristic conservative: a name that
    /// was visible to the compiler is a real compiler diagnostic, never an "unbuilt module" excuse.
    #[serde(default)]
    pub visible_declarations: Vec<String>,
    /// Java inputs existed but the lenient-stub overlay could not be built. Such a module did not
    /// analyze the source set it claims and therefore cannot count as clean.
    #[serde(default)]
    pub java_stub_failed: bool,
    /// Classpath entries the plan names that are not on disk. A missing jar is an incomplete open:
    /// the errors it causes are not a measure of the sources that were actually checked.
    #[serde(default)]
    pub missing_classpath_entries: usize,
    /// Every source the plan reads was readable, nothing was dropped for the plan budget, Java stubs
    /// were built when Java sources existed, and every classpath entry exists. Errors do not clear
    /// this: a fully opened module can still fail to check.
    #[serde(default)]
    pub open_complete: bool,
    /// Microseconds for the definition lookup the server runs once the index exists.
    /// `None` when this record did not issue that query. Never copied from `elapsed_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition_query_us: Option<u64>,
    /// Microseconds for the references scan the server runs over the indexes it already has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub references_query_us: Option<u64>,
    pub error_count: usize,
    pub warning_count: usize,
    pub diagnostics: Vec<DiagnosticRecord>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticRecord {
    pub file: PathBuf,
    pub line: u32,
    pub severity: String,
    pub message: String,
}

#[derive(Clone, Copy, Debug)]
pub struct PlanOptions {
    /// Include test source roots (and test-only modules) in the scan.
    pub include_tests: bool,
    pub depth: DependencyDepth,
    /// Append the platform JDK's bootclasspath root (`lib/modules`, or `jre/lib/rt.jar` on a
    /// pre-jimage JDK) to every module's classpath. Without it the analysis
    /// silently falls back to the bundled `.kotlin_builtins`, which reports errors on `java.*` and on
    /// mapped collection members that a real JDK resolves — pure noise in a parity scan.
    pub jdk_modules: bool,
    /// Stop adding inferred sources once their combined file count would exceed this. Each module
    /// still runs in its own bounded-lifetime child process, so a pathological file cannot retain
    /// memory in the driver or in the next module.
    pub max_inferred_files: usize,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            include_tests: false,
            depth: DependencyDepth::Direct,
            jdk_modules: true,
            max_inferred_files: 4_000,
        }
    }
}

/// Lists the source files under one source root. Injected so [`plan_modules`] is testable without a
/// worktree, and so the driver can reuse one directory walk across the modules that share a root.
pub trait SourceLister {
    fn list(&self, root: &Path) -> Vec<PathBuf>;
}

impl<F: Fn(&Path) -> Vec<PathBuf>> SourceLister for F {
    fn list(&self, root: &Path) -> Vec<PathBuf> {
        self(root)
    }
}

fn is_kotlin(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()) == Some("kt")
}

fn is_java(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()) == Some("java")
}

/// Build one plan per module with at least one Kotlin source of its own.
///
/// A module with no Kotlin is not "passing" — it is not a Kotlin compilation at all, and including
/// it would inflate every ratio the scan reports.
pub fn plan_modules(
    model: &ProjectModel,
    lister: &dyn SourceLister,
    options: PlanOptions,
) -> Vec<ModulePlan> {
    let jdk = options
        .jdk_modules
        .then(|| krusty::jvm::classpath::platform_jdk_modules(model.jdk_home.as_deref()))
        .flatten();
    let index_of: HashMap<&str, usize> = model
        .modules
        .iter()
        .enumerate()
        .filter_map(|(index, module)| Some((module.id.as_ref()?.as_str(), index)))
        .collect();
    // One walk per source root, shared by every module that declares it.
    let mut listed: HashMap<&Path, Vec<PathBuf>> = HashMap::new();
    for module in &model.modules {
        for root in &module.source_roots {
            listed
                .entry(root.path.as_path())
                .or_insert_with(|| lister.list(&root.path));
        }
    }
    // A source root nested inside another module's root belongs to that other module; without this
    // the outer module would claim its files and report diagnostics twice.
    let all_roots: Vec<&Path> = listed.keys().copied().collect();
    // The SAME root declared by two modules has one owner — the first module to declare it. Letting
    // both claim it checks every one of its files twice, which double-counts those errors in the
    // clusters and in the module totals.
    let mut owner: HashMap<&Path, usize> = HashMap::new();
    for (index, module) in model.modules.iter().enumerate() {
        for root in &module.source_roots {
            owner.entry(root.path.as_path()).or_insert(index);
        }
    }

    // Partition every module's files ONCE. A dependency's file list is read by each of its
    // dependents — in a repository the size of intellij-community that is tens of thousands of
    // lookups, so recomputing the nested-root filter per (module, dependency) pair is what makes
    // planning quadratic.
    let owned: Vec<(Vec<PathBuf>, Vec<PathBuf>)> = model
        .modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            let mut kotlin = BTreeSet::new();
            let mut java = BTreeSet::new();
            for root in &module.source_roots {
                if root.kind == SourceRootKind::Test && !options.include_tests {
                    continue;
                }
                if owner.get(root.path.as_path()) != Some(&index) {
                    continue;
                }
                let nested: Vec<&Path> = all_roots
                    .iter()
                    .copied()
                    .filter(|candidate| {
                        *candidate != root.path && candidate.starts_with(&root.path)
                    })
                    .collect();
                for path in listed.get(root.path.as_path()).into_iter().flatten() {
                    if nested.iter().any(|inner| path.starts_with(inner)) {
                        continue;
                    }
                    if is_kotlin(path) {
                        kotlin.insert(path.clone());
                    } else if is_java(path) {
                        java.insert(path.clone());
                    }
                }
            }
            (
                kotlin.into_iter().collect::<Vec<_>>(),
                java.into_iter().collect::<Vec<_>>(),
            )
        })
        .collect();

    let mut plans = Vec::new();
    // A Kotlin declaration is not its path. Each dependency file is inventoried once per plan.
    let mut kotlin_declarations: HashMap<PathBuf, CachedDeclarations> = HashMap::new();
    for (index, module) in model.modules.iter().enumerate() {
        let (checked, java) = &owned[index];
        if checked.is_empty() {
            continue;
        }
        let (checked, own_java) = (checked.clone(), java.clone());
        let mut inferred = Vec::new();
        let mut dependency_java = Vec::new();
        for dependency in resolution_dependencies(model, &index_of, index, options.depth) {
            let (kotlin, java) = &owned[dependency];
            inferred.extend(kotlin.iter().cloned());
            dependency_java.extend(java.iter().cloned());
        }
        let own: HashSet<&PathBuf> = checked.iter().collect();
        inferred.retain(|path| !own.contains(path));
        inferred.sort();
        inferred.dedup();
        let own_java_set: HashSet<&PathBuf> = own_java.iter().collect();
        dependency_java.retain(|path| !own_java_set.contains(path));
        dependency_java.sort();
        dependency_java.dedup();
        // ONE budget over everything a worker must read: capping only the Kotlin side let a module
        // with a wide dependency graph pull in tens of thousands of Java files, which is exactly the
        // memory blowup the cap exists to prevent.
        //
        // The module's OWN Java is outside the budget — it is what the module's own Kotlin resolves
        // against, so dropping it would manufacture unresolved references in the very files the scan
        // reports on.
        //
        // Files the checked sources name are spent first, Java and Kotlin alike. An alphabetical
        // cap, or a cap already spent on other inferred Kotlin, drops `Widget.java` / `Widget.kt`
        // (and, on an unbuilt IntelliJ module, `Project.java` and `GitBranch.kt`) even though
        // those are the names the module calls. Star-imported Java packages and the alphabetical
        // remainder take only what the named files leave.
        let inferred_total = inferred.len();
        let dependency_total = dependency_java.len();
        let budget = options.max_inferred_files;
        let features = language_features(&module.kotlinc_args);
        let (ranked_java, ranked_kotlin) = if inferred_total + dependency_total > budget {
            let targets = reference_targets(&checked);
            (
                rank_dependency_sources(dependency_java, &targets, "java", true, None, &features),
                rank_dependency_sources(
                    inferred,
                    &targets,
                    "kt",
                    false,
                    Some(&mut kotlin_declarations),
                    &features,
                ),
            )
        } else {
            (unranked(dependency_java), unranked(inferred))
        };
        let specific_java = ranked_java.specific.min(budget);
        let mut remaining = budget - specific_java;
        let specific_kotlin = ranked_kotlin.specific.min(remaining);
        remaining -= specific_kotlin;
        let rest_kotlin_total = ranked_kotlin
            .files
            .len()
            .saturating_sub(ranked_kotlin.specific);
        let rest_kotlin = rest_kotlin_total.min(remaining);
        remaining -= rest_kotlin;
        let packaged_java = ranked_java.packaged.min(remaining);
        remaining -= packaged_java;
        let rest_java_total = ranked_java
            .files
            .len()
            .saturating_sub(ranked_java.specific + ranked_java.packaged);
        let rest_java = rest_java_total.min(remaining);
        let inferred = keep_ranked(&ranked_kotlin, specific_kotlin, 0, rest_kotlin);
        let dependency_java = keep_ranked(&ranked_java, specific_java, packaged_java, rest_java);
        let truncated = inferred.len() < inferred_total || dependency_java.len() < dependency_total;
        let mut java = own_java;
        java.extend(dependency_java);
        plans.push(ModulePlan {
            module: module
                .id
                .as_ref()
                .map_or_else(|| module.display_name.clone(), |id| id.as_str().to_string()),
            checked,
            inferred,
            java,
            classpath: module
                .classpath
                .iter()
                .cloned()
                .chain(jdk.clone())
                .collect(),
            language_features: features,
            truncated,
        });
    }
    plans
}

struct RankedFiles {
    files: Vec<PathBuf>,
    /// Files the checked sources name, packed at the front of `files`.
    specific: usize,
    /// Other files in a star-imported package, packed after the specific files.
    packaged: usize,
}

fn unranked(files: Vec<PathBuf>) -> RankedFiles {
    RankedFiles {
        files,
        specific: 0,
        packaged: 0,
    }
}

fn keep_ranked(
    ranked: &RankedFiles,
    specific: usize,
    packaged: usize,
    rest: usize,
) -> Vec<PathBuf> {
    let mut kept = Vec::with_capacity(specific + packaged + rest);
    kept.extend(ranked.files.iter().take(specific).cloned());
    kept.extend(
        ranked
            .files
            .iter()
            .skip(ranked.specific)
            .take(packaged)
            .cloned(),
    );
    kept.extend(
        ranked
            .files
            .iter()
            .skip(ranked.specific + ranked.packaged)
            .take(rest)
            .cloned(),
    );
    kept
}

struct ReferenceTargets {
    /// Package segments plus the simple name, with no extension.
    types: Vec<Vec<String>>,
    /// The same names as `types`, joined with `/` so they compare to a `TypeName` path.
    type_paths: Vec<String>,
    packages: Vec<Vec<String>>,
}

fn reference_targets(checked: &[PathBuf]) -> ReferenceTargets {
    let mut types = Vec::new();
    let mut packages = Vec::new();
    for path in checked {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for candidate in krusty::source::dependency_candidates(SourceKind::Kotlin, &text) {
            let (dotted, wildcard) = candidate
                .strip_suffix(".*")
                .map_or((candidate.as_str(), false), |package| (package, true));
            let segments: Vec<String> = dotted
                .split('.')
                .filter(|segment| !segment.is_empty())
                .map(str::to_string)
                .collect();
            if segments.is_empty() {
                continue;
            }
            if wildcard {
                packages.push(segments);
            } else if segments.len() >= 2 {
                // `lib.Widget.answer` names Widget as well as the member. Every proper prefix is a
                // candidate file, which is the same closure the editor uses for a qualified type.
                for end in 2..=segments.len() {
                    types.push(segments[..end].to_vec());
                }
            }
        }
    }
    types.sort();
    types.dedup();
    let type_paths = types.iter().map(|segments| segments.join("/")).collect();
    packages.sort();
    packages.dedup();
    ReferenceTargets {
        types,
        type_paths,
        packages,
    }
}

/// The language features and published classifiers of one dependency file.
struct CachedDeclarations {
    features: Vec<String>,
    classifiers: Vec<krusty::types::TypeName>,
}

/// Named dependency sources first. Java also ranks a star-imported package ahead of the rest.
///
/// The plan's file budget is shared. Path order drops a sibling the module actually calls.
fn rank_dependency_sources(
    paths: Vec<PathBuf>,
    targets: &ReferenceTargets,
    extension: &str,
    rank_packages: bool,
    mut kotlin_declarations: Option<&mut HashMap<PathBuf, CachedDeclarations>>,
    features: &[String],
) -> RankedFiles {
    if targets.types.is_empty() && !(rank_packages && !targets.packages.is_empty()) {
        return unranked(paths);
    }
    let mut by_stem: HashMap<std::ffi::OsString, Vec<usize>> = HashMap::new();
    if kotlin_declarations.is_none() {
        for (index, path) in paths.iter().enumerate() {
            if path.extension().and_then(|ext| ext.to_str()) != Some(extension) {
                continue;
            }
            if let Some(stem) = path.file_stem() {
                by_stem.entry(stem.to_owned()).or_default().push(index);
            }
        }
    }
    // 0 = a file the checked sources name, 1 = a star-imported package, 2 = the rest.
    // The index keeps the existing path order inside each rank.
    // Java files are the language's path for a type. A Kotlin type is the declaration, which
    // need not use that file name or directory.
    let mut rank = vec![2u8; paths.len()];
    if let Some(cache) = kotlin_declarations.as_mut() {
        for (index, path) in paths.iter().enumerate() {
            if kotlin_declares_target(path, targets, cache, features) {
                rank[index] = 0;
            }
        }
    } else {
        for segments in &targets.types {
            let Some(name) = segments.last() else {
                continue;
            };
            let Some(indices) = by_stem.get(std::ffi::OsStr::new(name)) else {
                continue;
            };
            let package = &segments[..segments.len() - 1];
            for &index in indices {
                if paths[index]
                    .parent()
                    .is_some_and(|directory| path_ends_with_segments(directory, package))
                {
                    rank[index] = 0;
                }
            }
        }
    }
    if rank_packages && !targets.packages.is_empty() {
        for (index, path) in paths.iter().enumerate() {
            if rank[index] == 0 {
                continue;
            }
            if java_directory_matches(path, &targets.packages) {
                rank[index] = 1;
            }
        }
    }
    let specific = rank.iter().filter(|rank| **rank == 0).count();
    let packaged = rank.iter().filter(|rank| **rank == 1).count();
    let mut order: Vec<usize> = (0..paths.len()).collect();
    order.sort_by_key(|&index| (rank[index], index));
    RankedFiles {
        files: order
            .into_iter()
            .map(|index| paths[index].clone())
            .collect(),
        specific,
        packaged,
    }
}

fn kotlin_declares_target(
    path: &Path,
    targets: &ReferenceTargets,
    cache: &mut HashMap<PathBuf, CachedDeclarations>,
    features: &[String],
) -> bool {
    let declared = cache
        .entry(path.to_path_buf())
        .or_insert_with(|| CachedDeclarations {
            features: features.to_vec(),
            classifiers: published_classifiers(path, features),
        });
    if declared.features.as_slice() != features {
        *declared = CachedDeclarations {
            features: features.to_vec(),
            classifiers: published_classifiers(path, features),
        };
    }
    declared
        .classifiers
        .iter()
        .any(|name| targets.type_paths.iter().any(|path| name.matches(path)))
}

/// Classifiers the header inventory publishes for one dependency file.
///
/// A parse error publishes none of that file's classifiers. A top-level `Widget::class` is not
/// a declaration of `Widget`.
fn published_classifiers(path: &Path, features: &[String]) -> Vec<krusty::types::TypeName> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let kind = if path.extension().and_then(|extension| extension.to_str()) == Some("kts") {
        SourceKind::KotlinScript
    } else {
        SourceKind::Kotlin
    };
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("File");
    let input = SourceInput::new(kind, &text).with_file_stem(stem);
    let mut enabled = LangFeatures::new();
    for feature in features {
        enabled.enable(feature);
    }
    crate::compiler_analysis::published_classifiers(std::slice::from_ref(&input), &enabled)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

fn java_directory_matches(path: &Path, packages: &[Vec<String>]) -> bool {
    path.parent().is_some_and(|directory| {
        packages
            .iter()
            .any(|suffix| path_ends_with_segments(directory, suffix))
    })
}

fn path_ends_with_segments(path: &Path, suffix: &[String]) -> bool {
    !suffix.is_empty()
        && path
            .components()
            .rev()
            .zip(suffix.iter().rev())
            .take(suffix.len())
            .all(|(component, expected)| component.as_os_str() == expected.as_str())
        && path.components().count() >= suffix.len()
}

/// `-XXLanguage:+Foo,-Bar` toggles, as bare feature names, from a module's compiler arguments.
fn language_features(kotlinc_args: &[String]) -> Vec<String> {
    let mut features = Vec::new();
    for argument in kotlinc_args {
        let Some(list) = argument.strip_prefix("-XXLanguage:") else {
            continue;
        };
        for entry in list.split(',') {
            if let Some(name) = entry.strip_prefix('+') {
                features.push(name.to_string());
            }
        }
    }
    features
}

/// Depth-selected dependencies, plus a JPS sibling whose class output directory is absent.
///
/// The absent directory is not a classpath jar. The sibling's sources are the metadata
/// navigation and this plan resolve against.
fn resolution_dependencies(
    model: &ProjectModel,
    index_of: &HashMap<&str, usize>,
    start: usize,
    depth: DependencyDepth,
) -> Vec<usize> {
    let mut indices = dependency_indices(model, index_of, start, depth);
    if model.kind != crate::project::ProviderKind::Jps {
        return indices;
    }
    for id in &model.modules[start].depends_on {
        let Some(&index) = index_of.get(id.as_str()) else {
            continue;
        };
        if index != start
            && model.modules[index].class_output_is_absent()
            && !indices.contains(&index)
        {
            indices.push(index);
        }
    }
    indices
}

fn dependency_indices(
    model: &ProjectModel,
    index_of: &HashMap<&str, usize>,
    start: usize,
    depth: DependencyDepth,
) -> Vec<usize> {
    match depth {
        DependencyDepth::None => Vec::new(),
        DependencyDepth::Direct => model.modules[start]
            .depends_on
            .iter()
            .filter_map(|id| index_of.get(id.as_str()).copied())
            .collect(),
        DependencyDepth::All => {
            let mut seen = HashSet::new();
            let mut queue = vec![start];
            let mut out = Vec::new();
            while let Some(index) = queue.pop() {
                for dependency in &model.modules[index].depends_on {
                    let Some(&next) = index_of.get(dependency.as_str()) else {
                        continue;
                    };
                    if next == start || !seen.insert(next) {
                        continue;
                    }
                    out.push(next);
                    queue.push(next);
                }
            }
            out
        }
    }
}

/// Analyze one module plan in this process.
pub fn run_plan(plan: &ModulePlan) -> ModuleReport {
    let started = std::time::Instant::now();
    // A file that cannot be read (missing, or not UTF-8 — intellij-community has both) analyzes as
    // empty. Its slot must stay, or every later file's diagnostics would shift onto the wrong path;
    // but an empty file produces no diagnostics, so silently defaulting would count it as passing.
    // Count them instead, and let the report say so.
    let read_all = |paths: &[PathBuf]| -> (Vec<String>, usize) {
        let mut unreadable = 0;
        let texts = paths
            .iter()
            .map(|path| match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(_) => {
                    unreadable += 1;
                    String::new()
                }
            })
            .collect();
        (texts, unreadable)
    };
    let (checked, unreadable_checked) = read_all(&plan.checked);
    let (inferred, unreadable_inferred) = read_all(&plan.inferred);
    let (java, unreadable_java) = read_all(&plan.java);
    let unreadable = unreadable_checked + unreadable_inferred + unreadable_java;

    let visible_declarations = plan
        .checked
        .iter()
        .chain(&plan.inferred)
        .chain(&plan.java)
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_string))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();

    let missing_classpath_entries = plan.classpath.iter().filter(|path| !path.exists()).count();
    let classpath = Arc::new(Classpath::new(plan.classpath.clone()));
    classpath.prepare_for_source_analysis();
    let mut features = LangFeatures::new();
    for feature in &plan.language_features {
        features.enable(feature);
    }
    let kotlin_sources = checked
        .iter()
        .chain(inferred.iter())
        .map(String::as_str)
        .collect::<Vec<_>>();
    let java_stubs = if java.is_empty() {
        None
    } else {
        stub_java_classpath(
            &plan.classpath,
            &classpath,
            &java,
            &kotlin_sources,
            &features,
        )
    };
    let java_stub_failed = !java.is_empty() && java_stubs.is_none();
    let classpath = java_stubs.unwrap_or(classpath);

    let inputs: Vec<SourceInput<'_>> = checked
        .iter()
        .chain(inferred.iter())
        .map(|text| SourceInput::new(SourceKind::Kotlin, text))
        .collect();
    let platform = JvmLibraries::new(classpath.clone());
    let analysis_started = std::time::Instant::now();
    let analysis = crate::compiler_analysis::analyze_source_inputs_prefix_with_features(
        &inputs,
        plan.checked.len(),
        inputs.len(),
        krusty::frontend::PlatformProvider::jvm(platform),
        &features,
    );

    let mut diagnostics = Vec::new();
    let mut error_count = 0;
    let mut warning_count = 0;
    for (index, file) in analysis.files.iter().enumerate().take(plan.checked.len()) {
        let text = &checked[index];
        for diagnostic in &file.diagnostics {
            let severity = match diagnostic.severity {
                krusty::diag::Severity::Error => {
                    error_count += 1;
                    "error"
                }
                _ => {
                    warning_count += 1;
                    "warning"
                }
            };
            if severity == "error" {
                diagnostics.push(DiagnosticRecord {
                    file: plan.checked[index].clone(),
                    line: line_of(text, diagnostic.span.lo as usize),
                    severity: severity.to_string(),
                    message: diagnostic.msg.clone(),
                });
            }
        }
    }
    // Stop the analysis clock before building navigation indexes. The query times below are only
    // the lookups, so they must not absorb parsing, type checking, or index construction.
    let analysis_elapsed = analysis_started.elapsed();
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let parse_us = analysis.parse_time.as_micros() as u64;
    let type_info_us = analysis_elapsed
        .saturating_sub(analysis.parse_time)
        .as_micros() as u64;
    let source_refs = checked
        .iter()
        .chain(inferred.iter())
        .map(String::as_str)
        .collect::<Vec<_>>();
    let indexes = crate::analysis::checked_definition_indexes(
        &source_refs,
        &analysis.files,
        &analysis.symbols,
        plan.checked.len(),
    );
    let queries = crate::analysis::measure_navigation_queries(&indexes);
    ModuleReport {
        module: plan.module.clone(),
        checked_files: plan.checked.len(),
        inferred_files: plan.inferred.len(),
        java_files: plan.java.len(),
        classpath_entries: plan.classpath.len(),
        elapsed_ms,
        parse_us: Some(parse_us),
        type_info_us: Some(type_info_us),
        status: module_status(error_count, plan.truncated, unreadable, java_stub_failed)
            .to_string(),
        truncated: plan.truncated,
        unreadable_files: unreadable,
        unreadable_checked_files: unreadable_checked,
        visible_declarations,
        java_stub_failed,
        missing_classpath_entries,
        open_complete: unreadable == 0
            && !java_stub_failed
            && !plan.truncated
            && missing_classpath_entries == 0,
        definition_query_us: Some(queries.definition_us),
        references_query_us: Some(queries.references_us),
        error_count,
        warning_count,
        diagnostics,
    }
}

fn module_status(
    error_count: usize,
    truncated: bool,
    unreadable_files: usize,
    java_stub_failed: bool,
) -> &'static str {
    if unreadable_files != 0 {
        "unreadable-input"
    } else if java_stub_failed {
        "java-stub-failed"
    } else if truncated {
        "truncated"
    } else if error_count == 0 {
        "ok"
    } else {
        "errors"
    }
}

fn line_of(text: &str, offset: usize) -> u32 {
    let end = offset.min(text.len());
    1 + text.as_bytes()[..end]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count() as u32
}

/// A classpath over `paths` with the module's Java sources as lenient stubs, the same stubs the
/// analysis worker installs, so a mixed Java/Kotlin module resolves its own Java types. It is the
/// compile's own: `classpath` stays unwritten.
///
/// The module's Kotlin classifiers are part of that world. A constructor parameter written as one
/// of them is that classifier; leaving the name unresolved reports a type mismatch on the Kotlin
/// call.
fn stub_java_classpath(
    paths: &[PathBuf],
    classpath: &Classpath,
    java_sources: &[String],
    kotlin_sources: &[&str],
    features: &LangFeatures,
) -> Option<Arc<Classpath>> {
    let stubs = crate::jvm_analysis::stub_java_beside_kotlin(
        java_sources,
        kotlin_sources,
        features,
        classpath,
    )?;
    let own = Classpath::new(paths.to_vec());
    own.prepare_for_source_analysis();
    own.set_stub_overlay(stubs);
    Some(Arc::new(own))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::{Module, ModuleId, ProviderKind, SourceRoot};

    struct Files(HashMap<PathBuf, Vec<PathBuf>>);

    impl SourceLister for Files {
        fn list(&self, root: &Path) -> Vec<PathBuf> {
            self.0.get(root).cloned().unwrap_or_default()
        }
    }

    fn files(entries: &[(&str, &[&str])]) -> Files {
        Files(
            entries
                .iter()
                .map(|(root, paths)| {
                    (
                        PathBuf::from(root),
                        paths.iter().map(PathBuf::from).collect(),
                    )
                })
                .collect(),
        )
    }

    fn diagnostic_lines(report: &ModuleReport) -> Vec<String> {
        assert_eq!(
            report.error_count,
            report
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.severity == "error")
                .count()
        );
        report
            .diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}: {}: {}",
                    diagnostic
                        .file
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or(""),
                    diagnostic.line,
                    diagnostic.severity,
                    diagnostic.message
                )
            })
            .collect()
    }

    fn list_tree(root: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(directory) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&directory) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found
    }

    fn module(id: &str, roots: Vec<SourceRoot>, deps: &[&str]) -> Module {
        let mut module = Module::new(ModuleId::raw(id), format!("/repo/{id}"));
        module.source_roots = roots;
        module.depends_on = deps.iter().map(|id| ModuleId::raw(*id)).collect();
        module
    }

    fn model(modules: Vec<Module>) -> ProjectModel {
        ProjectModel {
            root: PathBuf::from("/repo"),
            kind: ProviderKind::Jps,
            jdk_home: None,
            modules,
            repository_libraries: Vec::new(),
        }
    }

    #[test]
    fn a_module_without_kotlin_gets_no_plan() {
        let model = model(vec![module(
            "java-only",
            vec![SourceRoot::source("/repo/java-only/src")],
            &[],
        )]);
        let listed = files(&[("/repo/java-only/src", &["/repo/java-only/src/A.java"])]);
        assert!(plan_modules(&model, &listed, PlanOptions::default()).is_empty());
    }

    #[test]
    fn own_kotlin_is_checked_and_own_java_becomes_a_stub() {
        let model = model(vec![module(
            "app",
            vec![SourceRoot::source("/repo/app/src")],
            &[],
        )]);
        let listed = files(&[(
            "/repo/app/src",
            &["/repo/app/src/A.kt", "/repo/app/src/B.java"],
        )]);
        let plans = plan_modules(&model, &listed, PlanOptions::default());
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].checked, vec![PathBuf::from("/repo/app/src/A.kt")]);
        assert_eq!(plans[0].java, vec![PathBuf::from("/repo/app/src/B.java")]);
        assert!(plans[0].inferred.is_empty());
    }

    #[test]
    fn test_roots_are_excluded_unless_asked_for() {
        let model = model(vec![module(
            "app",
            vec![
                SourceRoot::source("/repo/app/src"),
                SourceRoot::test("/repo/app/test"),
            ],
            &[],
        )]);
        let listed = files(&[
            ("/repo/app/src", &["/repo/app/src/A.kt"]),
            ("/repo/app/test", &["/repo/app/test/T.kt"]),
        ]);
        let plans = plan_modules(&model, &listed, PlanOptions::default());
        assert_eq!(plans[0].checked, vec![PathBuf::from("/repo/app/src/A.kt")]);
        let with_tests = plan_modules(
            &model,
            &listed,
            PlanOptions {
                include_tests: true,
                ..PlanOptions::default()
            },
        );
        assert_eq!(with_tests[0].checked.len(), 2);
    }

    #[test]
    fn a_dependency_contributes_inferred_kotlin_and_java_stubs() {
        let model = model(vec![
            module("app", vec![SourceRoot::source("/repo/app/src")], &["lib"]),
            module("lib", vec![SourceRoot::source("/repo/lib/src")], &[]),
        ]);
        let listed = files(&[
            ("/repo/app/src", &["/repo/app/src/A.kt"]),
            (
                "/repo/lib/src",
                &["/repo/lib/src/L.kt", "/repo/lib/src/J.java"],
            ),
        ]);
        let plans = plan_modules(&model, &listed, PlanOptions::default());
        let app = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert_eq!(app.checked, vec![PathBuf::from("/repo/app/src/A.kt")]);
        assert_eq!(app.inferred, vec![PathBuf::from("/repo/lib/src/L.kt")]);
        assert_eq!(app.java, vec![PathBuf::from("/repo/lib/src/J.java")]);
    }

    #[test]
    fn depth_none_drops_dependency_sources_and_depth_all_walks_the_closure() {
        let model = model(vec![
            module("app", vec![SourceRoot::source("/repo/app/src")], &["mid"]),
            module("mid", vec![SourceRoot::source("/repo/mid/src")], &["deep"]),
            module("deep", vec![SourceRoot::source("/repo/deep/src")], &[]),
        ]);
        let listed = files(&[
            ("/repo/app/src", &["/repo/app/src/A.kt"]),
            ("/repo/mid/src", &["/repo/mid/src/M.kt"]),
            ("/repo/deep/src", &["/repo/deep/src/D.kt"]),
        ]);
        let plan_with = |depth| {
            plan_modules(
                &model,
                &listed,
                PlanOptions {
                    depth,
                    ..PlanOptions::default()
                },
            )
            .into_iter()
            .find(|plan| plan.module == "app")
            .unwrap()
        };
        // None used to leave `inferred` empty. A direct JPS dependency with no class-output
        // directory is now inlined, because there is no jar to compile against. `mid` has no
        // output directory, so None includes its source. None still does not walk the closure:
        // `deep` stays out until All. Direct still sees only `mid`.
        assert_eq!(
            plan_with(DependencyDepth::None).inferred,
            vec![PathBuf::from("/repo/mid/src/M.kt")]
        );
        assert_eq!(plan_with(DependencyDepth::Direct).inferred.len(), 1);
        assert_eq!(plan_with(DependencyDepth::All).inferred.len(), 2);
    }

    #[test]
    fn depth_none_keeps_an_unbuilt_jps_sibling_and_drops_a_built_one() {
        let built_output = crate::project::TempTree::new("jps-built-output");
        let classes = built_output.directory("out");
        let mut built = module("built", vec![SourceRoot::source("/repo/built/src")], &[]);
        built.outputs = vec![crate::project::model::ModuleOutput::classes(
            classes.clone(),
        )];
        let mut unbuilt = module(
            "unbuilt",
            vec![SourceRoot::source("/repo/unbuilt/src")],
            &[],
        );
        unbuilt.outputs = vec![crate::project::model::ModuleOutput::classes(
            "/repo/unbuilt/out",
        )];
        let app = module(
            "app",
            vec![SourceRoot::source("/repo/app/src")],
            &["built", "unbuilt", "mid"],
        );
        let mut mid = module("mid", vec![SourceRoot::source("/repo/mid/src")], &["deep"]);
        mid.outputs = vec![crate::project::model::ModuleOutput::classes(classes)];
        let model = model(vec![
            app,
            built,
            unbuilt,
            mid,
            module("deep", vec![SourceRoot::source("/repo/deep/src")], &[]),
        ]);
        let listed = files(&[
            ("/repo/app/src", &["/repo/app/src/A.kt"]),
            ("/repo/built/src", &["/repo/built/src/Built.kt"]),
            ("/repo/unbuilt/src", &["/repo/unbuilt/src/Unbuilt.kt"]),
            ("/repo/mid/src", &["/repo/mid/src/M.kt"]),
            ("/repo/deep/src", &["/repo/deep/src/D.kt"]),
        ]);
        let plan_with = |depth| {
            plan_modules(
                &model,
                &listed,
                PlanOptions {
                    depth,
                    ..PlanOptions::default()
                },
            )
            .into_iter()
            .find(|plan| plan.module == "app")
            .unwrap()
        };
        let none = plan_with(DependencyDepth::None);
        assert_eq!(
            none.inferred,
            vec![PathBuf::from("/repo/unbuilt/src/Unbuilt.kt")],
            "only the sibling with no output directory is inlined"
        );
        assert_eq!(plan_with(DependencyDepth::Direct).inferred.len(), 3);
        assert_eq!(plan_with(DependencyDepth::All).inferred.len(), 4);
    }

    #[test]
    fn a_dependency_cycle_terminates() {
        let model = model(vec![
            module("a", vec![SourceRoot::source("/repo/a/src")], &["b"]),
            module("b", vec![SourceRoot::source("/repo/b/src")], &["a"]),
        ]);
        let listed = files(&[
            ("/repo/a/src", &["/repo/a/src/A.kt"]),
            ("/repo/b/src", &["/repo/b/src/B.kt"]),
        ]);
        let plans = plan_modules(
            &model,
            &listed,
            PlanOptions {
                depth: DependencyDepth::All,
                ..PlanOptions::default()
            },
        );
        let a = plans.iter().find(|plan| plan.module == "a").unwrap();
        assert_eq!(a.inferred, vec![PathBuf::from("/repo/b/src/B.kt")]);
    }

    #[test]
    fn a_nested_source_root_belongs_to_the_module_that_declares_it() {
        let model = model(vec![
            module("outer", vec![SourceRoot::source("/repo/outer")], &[]),
            module("inner", vec![SourceRoot::source("/repo/outer/inner")], &[]),
        ]);
        let listed = files(&[
            (
                "/repo/outer",
                &["/repo/outer/O.kt", "/repo/outer/inner/I.kt"],
            ),
            ("/repo/outer/inner", &["/repo/outer/inner/I.kt"]),
        ]);
        let plans = plan_modules(&model, &listed, PlanOptions::default());
        let outer = plans.iter().find(|plan| plan.module == "outer").unwrap();
        assert_eq!(outer.checked, vec![PathBuf::from("/repo/outer/O.kt")]);
    }

    #[test]
    fn inferred_sources_are_capped() {
        let model = model(vec![
            module("app", vec![SourceRoot::source("/repo/app/src")], &["lib"]),
            module("lib", vec![SourceRoot::source("/repo/lib/src")], &[]),
        ]);
        let listed = files(&[
            ("/repo/app/src", &["/repo/app/src/A.kt"]),
            (
                "/repo/lib/src",
                &[
                    "/repo/lib/src/1.kt",
                    "/repo/lib/src/2.kt",
                    "/repo/lib/src/3.kt",
                ],
            ),
        ]);
        let plans = plan_modules(
            &model,
            &listed,
            PlanOptions {
                max_inferred_files: 2,
                ..PlanOptions::default()
            },
        );
        let app = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert_eq!(app.inferred.len(), 2);
        assert!(app.truncated, "a capped plan must say so");
    }

    #[test]
    fn the_jdk_can_be_kept_off_the_classpath() {
        let model = model(vec![module(
            "app",
            vec![SourceRoot::source("/repo/app/src")],
            &[],
        )]);
        let listed = files(&[("/repo/app/src", &["/repo/app/src/A.kt"])]);
        let plans = plan_modules(
            &model,
            &listed,
            PlanOptions {
                jdk_modules: false,
                ..PlanOptions::default()
            },
        );
        assert!(plans[0].classpath.is_empty());
    }

    #[test]
    fn a_root_declared_by_two_modules_is_checked_once() {
        let model = model(vec![
            module("first", vec![SourceRoot::source("/repo/shared/src")], &[]),
            module("second", vec![SourceRoot::source("/repo/shared/src")], &[]),
        ]);
        let listed = files(&[("/repo/shared/src", &["/repo/shared/src/A.kt"])]);
        let plans = plan_modules(&model, &listed, PlanOptions::default());
        assert_eq!(
            plans.len(),
            1,
            "the second declaration must not check the same file again: {plans:?}"
        );
        assert_eq!(plans[0].module, "first");
    }

    /// The module names are chosen so the DEPENDENCY sorts first: a budget implemented by sorting
    /// everything together and truncating keeps whatever sorts earliest, which silently drops the
    /// module's own Java — the files its own Kotlin resolves against — while the counts still look
    /// plausible. Assert identity, not just length.
    #[test]
    fn the_budget_covers_java_but_never_drops_the_modules_own_java() {
        let model = model(vec![
            module(
                "zapp",
                vec![SourceRoot::source("/repo/zapp/src")],
                &["alib"],
            ),
            module("alib", vec![SourceRoot::source("/repo/alib/src")], &[]),
        ]);
        let listed = files(&[
            (
                "/repo/zapp/src",
                &[
                    "/repo/zapp/src/A.kt",
                    "/repo/zapp/src/Own1.java",
                    "/repo/zapp/src/Own2.java",
                ],
            ),
            (
                "/repo/alib/src",
                &[
                    "/repo/alib/src/L.kt",
                    "/repo/alib/src/J1.java",
                    "/repo/alib/src/J2.java",
                    "/repo/alib/src/J3.java",
                ],
            ),
        ]);
        let plans = plan_modules(
            &model,
            &listed,
            PlanOptions {
                max_inferred_files: 2,
                ..PlanOptions::default()
            },
        );
        let app = plans.iter().find(|plan| plan.module == "zapp").unwrap();
        assert!(app.truncated, "a plan over budget must say so");
        assert_eq!(app.inferred, vec![PathBuf::from("/repo/alib/src/L.kt")]);
        for own in ["/repo/zapp/src/Own1.java", "/repo/zapp/src/Own2.java"] {
            assert!(
                app.java.contains(&PathBuf::from(own)),
                "the module's own Java must survive the budget: {:?}",
                app.java
            );
        }
        assert!(
            app.java.len() < 5,
            "the dependency's Java is subject to the budget: {:?}",
            app.java
        );
    }

    /// Path order would keep `Aaa.java` and drop the sibling the module calls. The budget still
    /// applies; it has to spend its slots on the referenced file.
    #[test]
    fn a_referenced_sibling_java_file_survives_an_alphabetical_budget() {
        let tree = crate::project::TempTree::new("parity-referenced-java");
        let widget = tree.path("lib/src/com/example/Widget.java");
        tree.write(
            "app/src/Use.kt",
            "package app\nfun use(): Int = com.example.Widget().size()\n",
        );
        tree.write(
            "lib/src/com/example/Aaa.java",
            "package com.example;\npublic class Aaa {}\n",
        );
        tree.write(
            "lib/src/com/example/Mmm.java",
            "package com.example;\npublic class Mmm {}\n",
        );
        tree.write(
            "lib/src/com/example/Widget.java",
            "package com.example;\npublic class Widget { public int size() { return 3; } }\n",
        );
        let mut app = module(
            "app",
            vec![SourceRoot::source(tree.path("app/src"))],
            &["lib"],
        );
        app.base_directory = tree.path("app");
        let mut lib = module("lib", vec![SourceRoot::source(tree.path("lib/src"))], &[]);
        lib.base_directory = tree.path("lib");
        let model = model(vec![app, lib]);
        let plans = plan_modules(
            &model,
            &list_tree,
            PlanOptions {
                max_inferred_files: 2,
                jdk_modules: false,
                ..PlanOptions::default()
            },
        );
        let app = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert!(
            app.java.iter().any(|path| path == &widget),
            "the referenced sibling must outrank the alphabetical prefix: {:?}",
            app.java
        );
        assert_eq!(app.java.len(), 2, "the budget still caps dependency Java");
        assert!(app.truncated);
        let report = run_plan(app);
        assert_eq!(diagnostic_lines(&report), Vec::<String>::new());
    }

    /// Inferred Kotlin used to spend the whole budget, so a module whose siblings are mostly
    /// Kotlin kept none of the Java it calls.
    #[test]
    fn a_referenced_sibling_java_file_survives_a_full_kotlin_budget() {
        let tree = crate::project::TempTree::new("parity-referenced-java-kotlin-budget");
        let widget = tree.path("lib/src/com/example/Widget.java");
        tree.write(
            "app/src/Use.kt",
            "package app\nfun use(): Int = com.example.Widget().size()\n",
        );
        tree.write(
            "lib/src/com/example/Widget.java",
            "package com.example;\npublic class Widget { public int size() { return 3; } }\n",
        );
        tree.write(
            "lib/src/com/example/Aaa.java",
            "package com.example;\npublic class Aaa {}\n",
        );
        for name in ["One", "Two", "Three"] {
            tree.write(
                &format!("lib/src/{name}.kt"),
                &format!("package lib\nclass {name}\n"),
            );
        }
        let mut app = module(
            "app",
            vec![SourceRoot::source(tree.path("app/src"))],
            &["lib"],
        );
        app.base_directory = tree.path("app");
        let mut lib = module("lib", vec![SourceRoot::source(tree.path("lib/src"))], &[]);
        lib.base_directory = tree.path("lib");
        let model = model(vec![app, lib]);
        let plans = plan_modules(
            &model,
            &list_tree,
            PlanOptions {
                max_inferred_files: 2,
                jdk_modules: false,
                ..PlanOptions::default()
            },
        );
        let app = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert!(
            app.java.iter().any(|path| path == &widget),
            "referenced Java is kept even when inferred Kotlin fills the budget: {:?}",
            app.java
        );
        assert!(
            app.inferred.len() < 3,
            "inferred Kotlin gives a slot to the referenced Java file: {:?}",
            app.inferred
        );
        assert!(app.truncated);
        let report = run_plan(app);
        assert_eq!(diagnostic_lines(&report), Vec::<String>::new());
    }

    /// Path order keeps `Aaa.kt` and drops the sibling Kotlin the module calls once the cap bites.
    #[test]
    fn a_referenced_sibling_kotlin_file_survives_an_alphabetical_budget() {
        let tree = crate::project::TempTree::new("parity-referenced-kotlin");
        let widget = tree.path("lib/src/lib/Widget.kt");
        tree.write(
            "app/src/Use.kt",
            "package app\nimport lib.Widget\nfun use(): Int = Widget.answer()\n",
        );
        tree.write("lib/src/Aaa.kt", "package other\nobject Aaa\n");
        tree.write("lib/src/Mmm.kt", "package other\nobject Mmm\n");
        tree.write(
            "lib/src/lib/Widget.kt",
            "package lib\nobject Widget { fun answer(): Int = 3 }\n",
        );
        let mut app = module(
            "app",
            vec![SourceRoot::source(tree.path("app/src"))],
            &["lib"],
        );
        app.base_directory = tree.path("app");
        let mut lib = module("lib", vec![SourceRoot::source(tree.path("lib/src"))], &[]);
        lib.base_directory = tree.path("lib");
        let model = model(vec![app, lib]);
        let plans = plan_modules(
            &model,
            &list_tree,
            PlanOptions {
                max_inferred_files: 2,
                jdk_modules: false,
                ..PlanOptions::default()
            },
        );
        let app = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert!(
            app.inferred.iter().any(|path| path == &widget),
            "the referenced sibling must outrank the alphabetical prefix: {:?}",
            app.inferred
        );
        assert_eq!(
            app.inferred.len(),
            2,
            "the budget still caps inferred Kotlin"
        );
        assert!(app.truncated);
        let report = run_plan(app);
        assert_eq!(diagnostic_lines(&report), Vec::<String>::new());
    }

    /// `Aaa.kt` declares `Widget`. A file named `Widget.kt` that declares something else must not
    /// take the only budget slot.
    #[test]
    fn a_referenced_kotlin_declaration_outranks_a_same_named_file() {
        let tree = crate::project::TempTree::new("parity-declared-kotlin");
        let declared = tree.path("lib/src/com/example/Aaa.kt");
        tree.write(
            "app/src/Use.kt",
            "package app\nimport com.example.Widget\nfun mention(widget: Widget) {}\n",
        );
        tree.write(
            "lib/src/com/example/Aaa.kt",
            "package com.example\nobject Widget\n",
        );
        tree.write(
            "lib/src/com/example/Widget.kt",
            "package com.example\nobject Other\n",
        );
        let mut app = module(
            "app",
            vec![SourceRoot::source(tree.path("app/src"))],
            &["lib"],
        );
        app.base_directory = tree.path("app");
        let mut lib = module("lib", vec![SourceRoot::source(tree.path("lib/src"))], &[]);
        lib.base_directory = tree.path("lib");
        let model = model(vec![app, lib]);
        let plans = plan_modules(
            &model,
            &list_tree,
            PlanOptions {
                max_inferred_files: 1,
                jdk_modules: false,
                ..PlanOptions::default()
            },
        );
        let app = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert_eq!(app.inferred, vec![declared]);
        assert!(app.truncated);
        let report = run_plan(app);
        assert_eq!(diagnostic_lines(&report), Vec::<String>::new());
    }

    /// `Widget::class` is a reference, not a declaration. The budget keeps the file that declares
    /// the object. A token scan of `Widget::class` followed by `fun` would keep `Aaa.kt` instead.
    #[test]
    fn a_class_literal_does_not_outrank_the_file_that_declares_the_type() {
        let tree = crate::project::TempTree::new("parity-class-literal");
        let declared = tree.path("lib/src/com/example/Widget.kt");
        tree.write(
            "app/src/Use.kt",
            "package app\nimport com.example.Widget\nfun mention(widget: Widget) {}\n",
        );
        tree.write(
            "lib/src/com/example/Aaa.kt",
            "package com.example\nval ref = Widget::class\nfun unused() = 1\n",
        );
        tree.write(
            "lib/src/com/example/Widget.kt",
            "package com.example\nobject Widget\n",
        );
        let mut app = module(
            "app",
            vec![SourceRoot::source(tree.path("app/src"))],
            &["lib"],
        );
        app.base_directory = tree.path("app");
        let mut lib = module("lib", vec![SourceRoot::source(tree.path("lib/src"))], &[]);
        lib.base_directory = tree.path("lib");
        let model = model(vec![app, lib]);
        let plans = plan_modules(
            &model,
            &list_tree,
            PlanOptions {
                max_inferred_files: 1,
                jdk_modules: false,
                ..PlanOptions::default()
            },
        );
        let app = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert_eq!(app.inferred, vec![declared]);
        assert!(app.truncated);
        let report = run_plan(app);
        assert_eq!(diagnostic_lines(&report), Vec::<String>::new());
    }

    /// The flag means "inputs were dropped", not "the plan was large". A module inside its budget
    /// must not raise a caveat the report then prints against it.
    #[test]
    fn a_plan_inside_its_budget_is_not_marked_truncated() {
        let model = model(vec![
            module("app", vec![SourceRoot::source("/repo/app/src")], &["lib"]),
            module("lib", vec![SourceRoot::source("/repo/lib/src")], &[]),
        ]);
        let listed = files(&[
            (
                "/repo/app/src",
                &[
                    "/repo/app/src/A.kt",
                    "/repo/app/src/Own1.java",
                    "/repo/app/src/Own2.java",
                ],
            ),
            ("/repo/lib/src", &["/repo/lib/src/L.kt"]),
        ]);
        let plans = plan_modules(
            &model,
            &listed,
            PlanOptions {
                max_inferred_files: 2,
                ..PlanOptions::default()
            },
        );
        let app = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert!(
            !app.truncated,
            "nothing was dropped: inferred={:?} java={:?}",
            app.inferred, app.java
        );
    }

    #[test]
    fn an_unreadable_source_is_counted_not_defaulted_away() {
        let tree = crate::project::TempTree::new("parity-unreadable");
        tree.write("app/src/Ok.kt", "package app\nfun fine(): Int = 1\n");
        let plan = ModulePlan {
            module: "app".to_string(),
            checked: vec![
                tree.path("app/src/Ok.kt"),
                tree.path("app/src/DoesNotExist.kt"),
            ],
            ..ModulePlan::default()
        };
        let report = run_plan(&plan);
        assert_eq!(report.unreadable_checked_files, 1);
        assert_eq!(report.unreadable_files, 1);
        assert_eq!(report.status, "unreadable-input");
    }

    #[test]
    fn an_unreadable_dependency_source_cannot_make_a_module_look_clean() {
        let tree = crate::project::TempTree::new("parity-unreadable-dependency");
        tree.write("app/src/Ok.kt", "package app\nfun fine(): Int = 1\n");
        let plan = ModulePlan {
            module: "app".to_string(),
            checked: vec![tree.path("app/src/Ok.kt")],
            inferred: vec![tree.path("lib/src/DoesNotExist.kt")],
            ..ModulePlan::default()
        };
        let report = run_plan(&plan);
        assert_eq!(report.error_count, 0);
        assert_eq!(report.unreadable_checked_files, 0);
        assert_eq!(report.unreadable_files, 1);
        assert_eq!(report.status, "unreadable-input");
    }

    #[test]
    fn language_toggles_come_from_the_modules_compiler_arguments() {
        assert_eq!(
            language_features(&[
                "-Xjvm-default=all".to_string(),
                "-XXLanguage:+NameBasedDestructuring,-Other".to_string(),
            ]),
            vec!["NameBasedDestructuring".to_string()]
        );
    }

    /// End to end on a real (tiny) worktree: plan from a model, read the files off disk, analyze,
    /// and report. Guards the wiring the unit tests above deliberately stub out — file reading, the
    /// checked/inferred split reaching the analyzer, and diagnostics landing on the right file.
    #[test]
    fn analyzing_a_real_module_reports_its_own_errors_only() {
        let tree = crate::project::TempTree::new("parity");
        tree.write("lib/src/Lib.kt", "package lib\nfun shared(): Int = 1\n");
        tree.write(
            "app/src/Ok.kt",
            "package app\nimport lib.shared\nfun fine(): Int = shared()\n",
        );
        tree.write(
            "app/src/Bad.kt",
            "package app\nfun broken(): Int = nope()\n",
        );
        let mut app = module(
            "app",
            vec![SourceRoot::source(tree.path("app/src"))],
            &["lib"],
        );
        app.base_directory = tree.path("app");
        let mut lib = module("lib", vec![SourceRoot::source(tree.path("lib/src"))], &[]);
        lib.base_directory = tree.path("lib");
        let model = model(vec![app, lib]);
        let lister = |root: &Path| {
            let mut found = Vec::new();
            let Ok(entries) = std::fs::read_dir(root) else {
                return found;
            };
            for entry in entries.flatten() {
                found.push(entry.path());
            }
            found
        };
        let plans = plan_modules(
            &model,
            &lister,
            PlanOptions {
                jdk_modules: false,
                ..PlanOptions::default()
            },
        );
        let plan = plans.iter().find(|plan| plan.module == "app").unwrap();
        assert_eq!(plan.checked.len(), 2, "both app files are checked");
        assert_eq!(plan.inferred.len(), 1, "the dependency is inferred");
        let report = run_plan(plan);
        assert_eq!(report.checked_files, 2);
        assert_eq!(report.status, "errors");
        assert!(report.visible_declarations.contains(&"Ok".to_string()));
        assert!(report.visible_declarations.contains(&"Bad".to_string()));
        assert!(report.visible_declarations.contains(&"Lib".to_string()));
        assert!(
            report
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.file.ends_with("Bad.kt")),
            "only the broken file may be reported: {:?}",
            report.diagnostics
        );
        assert!(
            report.open_complete,
            "errors do not mean the module failed to open"
        );
        assert_eq!(report.missing_classpath_entries, 0);
        assert!(
            report.definition_query_us.is_some() && report.references_query_us.is_some(),
            "definition and references lookups are timed on their own"
        );
        let parse_us = report.parse_us.expect("parsing is timed");
        let type_info_us = report.type_info_us.expect("type information is timed");
        assert!(parse_us > 0, "three files take measurable parse time");
        assert!(
            type_info_us > 0 && parse_us / 1000 <= report.elapsed_ms,
            "type information is the analysis remainder, and parsing is part of the module's time"
        );
    }

    #[test]
    fn a_missing_classpath_entry_is_an_incomplete_open() {
        let tree = crate::project::TempTree::new("parity-missing-classpath");
        tree.write("app/src/Ok.kt", "package app\nfun fine(): Int = 1\n");
        let plan = ModulePlan {
            module: "app".to_string(),
            checked: vec![tree.path("app/src/Ok.kt")],
            classpath: vec![tree.path("missing-stdlib.jar")],
            ..ModulePlan::default()
        };
        let report = run_plan(&plan);
        assert_eq!(report.missing_classpath_entries, 1);
        assert!(!report.open_complete);
        assert_eq!(report.unreadable_files, 0);
        assert!(report.definition_query_us.is_some());
        assert!(report.references_query_us.is_some());
    }

    #[test]
    fn dependency_depth_parses_its_spellings() {
        assert_eq!(DependencyDepth::parse("none"), Some(DependencyDepth::None));
        assert_eq!(
            DependencyDepth::parse("direct"),
            Some(DependencyDepth::Direct)
        );
        assert_eq!(DependencyDepth::parse("all"), Some(DependencyDepth::All));
        assert_eq!(DependencyDepth::parse("deep"), None);
    }

    #[test]
    fn line_numbers_are_one_based() {
        assert_eq!(line_of("a\nb\nc", 0), 1);
        assert_eq!(line_of("a\nb\nc", 2), 2);
        assert_eq!(line_of("a\nb\nc", 999), 3);
        assert_eq!(
            line_of("é\nnext", 1),
            1,
            "a non-boundary byte offset must not panic"
        );
    }

    #[test]
    fn incomplete_inputs_never_count_as_clean() {
        assert_eq!(module_status(0, true, 0, false), "truncated");
        assert_eq!(module_status(0, false, 1, false), "unreadable-input");
        assert_eq!(module_status(0, false, 0, true), "java-stub-failed");
        assert_eq!(module_status(0, false, 0, false), "ok");
        assert_eq!(module_status(1, false, 0, false), "errors");
    }

    /// A Java constructor parameter written as a Kotlin classifier in the same module is that
    /// classifier. Stubbing the Java file against the classpath alone leaves the name unresolved,
    /// and the Kotlin call then reports a type mismatch kotlinc does not.
    #[test]
    fn a_java_constructor_uses_the_modules_kotlin_classifier() {
        let tree = crate::project::TempTree::new("java-kotlin-classifier");
        tree.write("app/src/Item.kt", "package app\ninterface Item\n");
        tree.write(
            "app/src/Box.java",
            "package app;\npublic class Box {\n    public Box(Item item) {}\n    public Item item() { return null; }\n}\n",
        );
        tree.write(
            "app/src/Use.kt",
            "package app\nfun use(item: Item): Item = Box(item).item()\n",
        );
        let mut app = module("app", vec![SourceRoot::source(tree.path("app/src"))], &[]);
        app.base_directory = tree.path("app");
        let model = model(vec![app]);
        let lister = |root: &Path| {
            let mut found = Vec::new();
            let Ok(entries) = std::fs::read_dir(root) else {
                return found;
            };
            for entry in entries.flatten() {
                found.push(entry.path());
            }
            found
        };
        let plans = plan_modules(&model, &lister, PlanOptions::default());
        let plan = plans.iter().find(|plan| plan.module == "app").unwrap();
        let report = run_plan(plan);
        assert_eq!(
            report.diagnostics,
            Vec::<DiagnosticRecord>::new(),
            "the Java constructor parameter is the Kotlin classifier"
        );
        assert_eq!(report.status, "ok");
    }
}
