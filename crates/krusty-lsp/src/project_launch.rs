//! Classpath and JDK chosen for one refreshed project model, and the log lines that describe them.
//!
//! Named JPS libraries are resolved on a background thread. `launch_from` publishes whatever is
//! already on disk; the editor republishes once that resolve finishes.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use krusty_lsp::project::maven_repository::{ensure_repository_libraries, InstallResult};
use krusty_lsp::project::model::RepositoryLibrary;
use krusty_lsp::{
    resolve_jdk, JdkRequest, LspOptions, ProcessRunner, ProjectFeedback, ProjectMessageKind,
    ProjectSync, ProviderKind, SystemEnvironment,
};

pub(super) fn describe_model(
    kind: ProviderKind,
    modules: usize,
    classpath: &[PathBuf],
    jdk_home: Option<&Path>,
) -> Vec<String> {
    const MAX_LISTED: usize = 60;
    let mut logs = vec![format!(
        "krusty: {} — {modules} module(s), {} classpath entr{}",
        kind.as_str(),
        classpath.len(),
        if classpath.len() == 1 { "y" } else { "ies" },
    )];
    logs.push(format!(
        "krusty: JDK = {}",
        jdk_home.map_or_else(|| "none".to_string(), |home| home.display().to_string()),
    ));
    if !classpath.is_empty() {
        let mut listing = String::from("krusty: classpath:");
        for entry in classpath.iter().take(MAX_LISTED) {
            listing.push_str("\n  ");
            listing.push_str(&entry.to_string_lossy());
        }
        if classpath.len() > MAX_LISTED {
            listing.push_str(&format!("\n  … {} more", classpath.len() - MAX_LISTED));
        }
        logs.push(listing);
    }
    logs
}

pub(super) fn launch_from(
    sync: &ProjectSync,
    options: &LspOptions,
    runner: &ProcessRunner,
) -> (Vec<PathBuf>, Option<PathBuf>) {
    let classpath = sync.project_classpath();
    if options.no_jdk() {
        return (classpath, None);
    }
    let toolchain = sync.model().and_then(|model| model.jdk_home.clone());
    let jdk = resolve_jdk(
        &SystemEnvironment,
        runner,
        &JdkRequest {
            explicit: options.jdk_home(),
            toolchain: toolchain.as_deref(),
            jvm_target: sync.jvm_target(),
        },
    );
    (classpath, jdk.map(|jdk| jdk.home))
}

/// The text the editor shows when repository resolution failed.
pub(super) fn repository_resolve_message(result: &InstallResult) -> Option<String> {
    result
        .error
        .as_ref()
        .map(|error| format!("krusty: repository libraries were not resolved: {error}"))
}

pub(super) struct RepositoryJob {
    kind: ProviderKind,
    root: PathBuf,
    libraries: Vec<RepositoryLibrary>,
}

/// JPS libraries that still have a jar missing. `None` when there is nothing to fetch,
/// including every non-JPS model.
pub(super) fn repository_job(sync: &ProjectSync) -> Option<RepositoryJob> {
    if sync.kind() != ProviderKind::Jps {
        return None;
    }
    let model = sync.model()?;
    let missing = model
        .repository_libraries
        .iter()
        .any(|library| library.jars.iter().any(|jar| !jar.is_file()));
    if !missing {
        return None;
    }
    Some(RepositoryJob {
        kind: sync.kind(),
        root: sync.root().to_path_buf(),
        libraries: model.repository_libraries.clone(),
    })
}

fn install_repository_job(job: &RepositoryJob) -> InstallResult {
    ensure_repository_libraries(job.kind, &job.root, &job.libraries)
}

struct ResolveShared {
    generation: u64,
    finished: Option<InstallResult>,
}

/// A Maven resolve that does not run on the caller. The editor polls `due_in` and
/// republishes when `take` returns.
pub(super) struct RepositoryResolveSlot {
    generation: u64,
    outstanding: bool,
    shared: Arc<Mutex<ResolveShared>>,
}

impl RepositoryResolveSlot {
    pub(super) fn new() -> Self {
        Self {
            generation: 0,
            outstanding: false,
            shared: Arc::new(Mutex::new(ResolveShared {
                generation: 0,
                finished: None,
            })),
        }
    }

    pub(super) fn start(&mut self, job: Option<RepositoryJob>) {
        self.start_with(job, install_repository_job);
    }

    fn start_with(
        &mut self,
        job: Option<RepositoryJob>,
        install: impl FnOnce(&RepositoryJob) -> InstallResult + Send + 'static,
    ) {
        let generation = {
            let mut shared = self
                .shared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            shared.generation = shared.generation.wrapping_add(1);
            shared.finished = None;
            shared.generation
        };
        self.generation = generation;
        let Some(job) = job else {
            self.outstanding = false;
            return;
        };
        self.outstanding = true;
        let shared = Arc::clone(&self.shared);
        std::thread::spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| install(&job))).unwrap_or_else(|_| {
                InstallResult {
                    error: Some("repository resolution panicked".to_string()),
                    ..InstallResult::default()
                }
            });
            let mut shared = shared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if shared.generation == generation {
                shared.finished = Some(result);
            }
        });
    }

    pub(super) fn take(&mut self) -> Option<InstallResult> {
        let mut shared = self
            .shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let finished = shared.finished.take()?;
        if shared.generation != self.generation {
            return None;
        }
        self.outstanding = false;
        Some(finished)
    }

    pub(super) fn due_in(&self) -> Option<Duration> {
        self.outstanding.then_some(Duration::from_millis(200))
    }
}

pub(super) fn next_worker_reconfigure_retry(now_ms: u64, previous_backoff_ms: u64) -> (u64, u64) {
    let backoff = if previous_backoff_ms == 0 {
        super::WORKER_RECONFIGURE_RETRY_INITIAL_MS
    } else {
        previous_backoff_ms
            .saturating_mul(2)
            .min(super::WORKER_RECONFIGURE_RETRY_MAX_MS)
    };
    (now_ms.saturating_add(backoff), backoff)
}

/// Republish the classpath after a background resolve. Jars that landed are what
/// `launch_from` returns; the resolver error is a window message and a log line.
pub(super) fn republish_libraries(
    host: &mut super::WorkerHost,
    result: InstallResult,
) -> ProjectFeedback {
    let Some(sync) = host.sync.as_mut() else {
        return ProjectFeedback::default();
    };
    let (classpath, jdk_home) = launch_from(sync, &host.options, &host.runner);
    let mut logs = describe_model(
        sync.kind(),
        sync.model().map_or(0, |model| model.modules.len()),
        &classpath,
        jdk_home.as_deref(),
    );
    let resolve_message = repository_resolve_message(&result);
    if let Some(text) = &resolve_message {
        logs.push(text.clone());
    }
    let missing =
        krusty_lsp::project::classpath_presence::missing_classpath_warning(&classpath, |entry| {
            entry.exists()
        });
    if let Some(warning) = &missing {
        logs.push(warning.clone());
    }
    let message = resolve_message
        .clone()
        .or(missing)
        .map(|text| (ProjectMessageKind::Warning, text));
    if result.installed == 0 {
        return ProjectFeedback {
            reanalyze: false,
            message,
            logs,
        };
    }
    let language = match sync.project_language_settings(host.options.language_arguments()) {
        Ok(language) => language,
        Err(error) => {
            logs.push(format!(
                "krusty: the project's language settings are refused: {error}"
            ));
            return ProjectFeedback {
                reanalyze: false,
                message: Some((
                    ProjectMessageKind::Error,
                    format!("krusty: the project's language settings are refused: {error}"),
                )),
                logs,
            };
        }
    };
    if let Err(error) =
        host.worker
            .reconfigure(&classpath, jdk_home.as_deref(), host.options.no_jdk())
    {
        let (retry_at, backoff) =
            next_worker_reconfigure_retry(host.now_ms(), host.worker_reconfigure_retry_backoff_ms);
        host.worker_reconfigure_retry_at_ms = Some(retry_at);
        host.worker_reconfigure_retry_backoff_ms = backoff;
        return ProjectFeedback {
            reanalyze: false,
            message: Some((
                ProjectMessageKind::Error,
                format!("krusty: could not restart analysis worker: {error}"),
            )),
            logs,
        };
    }
    host.worker_reconfigure_retry_at_ms = None;
    host.worker_reconfigure_retry_backoff_ms = 0;
    host.platform_classpath =
        krusty_lsp::effective_platform_classpath(jdk_home.as_deref(), host.options.no_jdk());
    host.worker.set_language_settings(language);
    ProjectFeedback {
        reanalyze: true,
        message,
        logs,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

    use krusty_lsp::project::model::{Module, ModuleId, ProjectModel};
    use krusty_lsp::project::provider::{ProbeError, ProjectProvider};
    use krusty_lsp::project::runner::CommandRunner;
    use krusty_lsp::{LspOptions, ProcessRunner, ProjectSync, ProviderKind};

    use super::*;

    struct FixedModel {
        root: PathBuf,
        model: ProjectModel,
    }

    impl ProjectProvider for FixedModel {
        fn kind(&self) -> ProviderKind {
            self.model.kind
        }

        fn root(&self) -> &Path {
            &self.root
        }

        fn watch_paths(&self) -> Vec<PathBuf> {
            Vec::new()
        }

        fn probe(&self, _runner: &dyn CommandRunner) -> Result<ProjectModel, ProbeError> {
            Ok(self.model.clone())
        }
    }

    fn library(jar: &Path) -> RepositoryLibrary {
        RepositoryLibrary {
            name: "annotations".to_string(),
            group: "org.jetbrains".to_string(),
            artifact: "annotations".to_string(),
            version: "26.0.2".to_string(),
            packaging: "jar".to_string(),
            include_transitive: false,
            excluded: Vec::new(),
            jars: vec![jar.to_path_buf()],
        }
    }

    fn opened(root: &Path, jar: &Path, kind: ProviderKind) -> ProjectSync {
        let mut module = Module::new(ModuleId::new("app", "main"), root);
        module.classpath.push(jar.to_path_buf());
        let mut model = ProjectModel::new(root, kind);
        model.modules = vec![module];
        model.repository_libraries = vec![library(jar)];
        let mut sync = ProjectSync::new(Box::new(FixedModel {
            root: root.to_path_buf(),
            model,
        }));
        sync.refresh(&ProcessRunner);
        sync
    }

    #[test]
    fn worker_reconfigure_retry_uses_capped_backoff() {
        assert_eq!(next_worker_reconfigure_retry(500, 0), (1_500, 1_000));
        assert_eq!(next_worker_reconfigure_retry(1_500, 1_000), (3_500, 2_000));
        assert_eq!(
            next_worker_reconfigure_retry(10_000, 30_000),
            (40_000, 30_000)
        );
        assert_eq!(
            next_worker_reconfigure_retry(u64::MAX - 10, 30_000),
            (u64::MAX, 30_000)
        );
    }

    #[test]
    fn launch_from_publishes_the_jar_the_resolver_has_written() {
        let root = std::env::temp_dir().join(format!("krusty-launch-from-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let jar = root.join("annotations-26.0.2.jar");
        let sync = opened(&root, &jar, ProviderKind::Jps);
        let options = LspOptions::parse(["-no-jdk".to_string()]).unwrap();
        let (before, _) = launch_from(&sync, &options, &ProcessRunner);
        assert!(before.iter().any(|entry| entry == &jar));
        assert!(!jar.is_file());
        assert!(repository_job(&sync).is_some());

        std::fs::write(&jar, b"jar").unwrap();
        let (after, _) = launch_from(&sync, &options, &ProcessRunner);
        assert!(after.iter().any(|entry| entry == &jar));
        assert!(jar.is_file());
        assert!(repository_job(&sync).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_gradle_model_does_not_schedule_jps_resolution() {
        let root =
            std::env::temp_dir().join(format!("krusty-launch-gradle-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let jar = root.join("missing.jar");
        let sync = opened(&root, &jar, ProviderKind::Gradle);
        assert!(repository_job(&sync).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_resolver_error_is_the_editor_message() {
        let text = repository_resolve_message(&InstallResult {
            installed: 0,
            failed: 1,
            error: Some("Maven embedder jars are not installed".to_string()),
        });
        assert_eq!(
            text.as_deref(),
            Some(
                "krusty: repository libraries were not resolved: Maven embedder jars are not installed"
            )
        );
        assert!(repository_resolve_message(&InstallResult::default()).is_none());
    }

    #[test]
    fn repository_resolution_returns_before_the_install_finishes() {
        let mut slot = RepositoryResolveSlot::new();
        let entered = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let entered_worker = Arc::clone(&entered);
        let release_worker = Arc::clone(&release);
        let job = RepositoryJob {
            kind: ProviderKind::Jps,
            root: PathBuf::from("."),
            libraries: Vec::new(),
        };
        slot.start_with(Some(job), move |_| {
            entered_worker.store(true, Ordering::SeqCst);
            while !release_worker.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            InstallResult {
                error: Some("repository unreachable".to_string()),
                failed: 1,
                ..InstallResult::default()
            }
        });
        let started = Instant::now();
        while !entered.load(Ordering::SeqCst) {
            assert!(started.elapsed() < Duration::from_secs(2));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(slot.take().is_none());
        assert!(slot.due_in().is_some());
        release.store(true, Ordering::SeqCst);
        let started = Instant::now();
        loop {
            if let Some(result) = slot.take() {
                assert_eq!(result.error.as_deref(), Some("repository unreachable"));
                assert!(slot.due_in().is_none());
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(2));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
