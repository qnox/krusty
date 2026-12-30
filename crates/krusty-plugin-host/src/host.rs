//! The plugin host: a JVM running the adapter on the provisioned compiler, which krusty drives over
//! its stdin and stdout.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use krusty_plugin_api::ir::{CallableIdentity, ClassName, ModuleIr};
use krusty_plugin_api::{ModuleIrPlugin, ModuleIrRefusal};

use crate::adapter;
use crate::environment::Environment;
use crate::fir::{GeneratedDeclarations, ModuleHeaders, ModuleStatuses};
use crate::process::{HostProcess, EXIT_GRACE};
use crate::protocol::{self, LoadedPlugin, Reply, Request, PROTOCOL};
use crate::provision::HostRuntime;
use crate::script_template::ScriptTemplateDefinition;
use crate::session::SessionRequest;

#[derive(Debug, PartialEq, Eq)]
pub enum HostError {
    /// The adapter did not compile.
    Build {
        detail: String,
    },
    Io {
        path: PathBuf,
        detail: String,
    },
    /// The JVM could not be started.
    Start {
        java: PathBuf,
        detail: String,
    },
    /// The host exited, or closed its end, before answering.
    Exited {
        status: String,
    },
    /// The host's output is not the protocol.
    Protocol {
        detail: String,
    },
    /// The host speaks another protocol version than this krusty.
    ProtocolVersion {
        host: u32,
    },
    /// The compiler the host loaded is not the build's exact Kotlin version.
    KotlinVersion {
        host: String,
        build: String,
    },
    /// The plugins refused the request, with kotlinc's own message: an unknown option, a missing
    /// required one, or a registrar that failed.
    Plugin {
        message: String,
    },
    /// A KSP processor reached an API member the KSP host does not implement yet. The module's
    /// processors cannot run on the host, rather than run on a partial answer.
    Unsupported {
        member: String,
    },
}

impl HostError {
    pub(crate) fn io(path: &Path, error: std::io::Error) -> Self {
        HostError::Io {
            path: path.to_path_buf(),
            detail: error.to_string(),
        }
    }
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Build { detail } => {
                write!(f, "could not compile krusty's plugin host: {detail}")
            }
            HostError::Io { path, detail } => write!(f, "{}: {detail}", path.display()),
            HostError::Start { java, detail } => write!(
                f,
                "could not start the plugin host with {}: {detail}",
                java.display()
            ),
            HostError::Exited { status } => write!(
                f,
                "the plugin host stopped before answering ({status}); its output above says why"
            ),
            HostError::Protocol { detail } => {
                write!(f, "the plugin host sent a malformed message: {detail}")
            }
            HostError::ProtocolVersion { host } => write!(
                f,
                "the plugin host speaks protocol {host}, but this krusty speaks {PROTOCOL}"
            ),
            HostError::KotlinVersion { host, build } => write!(
                f,
                "the plugin host loaded kotlinc {host}, but the build's Kotlin version is {build}"
            ),
            HostError::Plugin { message } => f.write_str(message),
            HostError::Unsupported { member } => write!(
                f,
                "krusty's KSP host does not implement {member} yet, which a processor uses"
            ),
        }
    }
}

impl std::error::Error for HostError {}

/// The host answers for the plugins it loaded: the compiler hands it a module through the plugin
/// API and gets back the module they leave, or the reason the host could not return one.
impl ModuleIrPlugin for Host {
    fn transform(&mut self, module: &ModuleIr) -> Result<ModuleIr, ModuleIrRefusal> {
        self.generate(module).map_err(|error| ModuleIrRefusal {
            message: error.to_string(),
        })
    }
}

/// A running host. Dropping it stops the process: it is asked to exit, and killed when it has not
/// within a grace interval.
pub struct Host {
    process: HostProcess,
}

impl Host {
    /// Starts a host on `runtime`, compiling the adapter first if the cache has none for it, and
    /// checks that it loaded the build's exact Kotlin version.
    pub fn start(
        runtime: &HostRuntime,
        env: &Environment,
        report: &mut dyn Write,
    ) -> Result<Host, HostError> {
        let jar = adapter::jar(runtime, env, report)?;
        let classpath = std::iter::once(&jar).chain(&runtime.compiler_classpath);
        let classpath = std::env::join_paths(classpath).map_err(|error| HostError::Start {
            java: runtime.java.clone(),
            detail: format!("the classpath cannot be passed to java: {error}"),
        })?;
        let mut command = runtime.java_command();
        command.arg("-cp").arg(classpath).arg(adapter::MAIN_CLASS);
        Host::spawn(command, &runtime.kotlin_version, EXIT_GRACE)
    }

    /// Runs `command` as a host and reads its greeting.
    fn spawn(command: Command, kotlin_version: &str, grace: Duration) -> Result<Host, HostError> {
        let mut process = HostProcess::spawn(command, grace, protocol::SHUTDOWN)?;
        let hello =
            protocol::read_hello(process.stdout()).map_err(|error| process.failure(error))?;
        if hello.protocol != PROTOCOL {
            return Err(HostError::ProtocolVersion {
                host: hello.protocol,
            });
        }
        if hello.kotlin_version != kotlin_version {
            return Err(HostError::KotlinVersion {
                host: hello.kotlin_version,
                build: kotlin_version.to_string(),
            });
        }
        Ok(Host { process })
    }

    /// Loads a plugin classpath as kotlinc's `-Xplugin` does, with `options` the `-P` values
    /// (`plugin:<id>:<key>=<value>`), and returns each registrar it declares, in the order kotlinc's
    /// service loader finds them, with the extensions it added. The registrars share one extension
    /// storage, as in kotlinc. An entry that is neither a directory nor a jar is refused, and so is a
    /// classpath declaring a legacy `ComponentRegistrar`, rather than loading as no plugin. What was
    /// loaded before is unloaded first; a failed load leaves nothing loaded.
    pub fn load(
        &mut self,
        entries: &[String],
        options: &[String],
    ) -> Result<Vec<LoadedPlugin>, HostError> {
        self.load_registrars(entries, &[], options)
    }

    /// Loads `entries` and `options`, registering only `registrars` when non-empty (refusing any
    /// requested registrar that the plugin classpath does not declare).
    pub fn load_registrars(
        &mut self,
        entries: &[String],
        registrars: &[String],
        options: &[String],
    ) -> Result<Vec<LoadedPlugin>, HostError> {
        let request = Request::Load {
            entries,
            registrars,
            options,
        };
        match self.exchange(&request)? {
            Reply::Loaded(plugins) => Ok(plugins),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("load")),
        }
    }

    /// Ends the loaded plugins' lifetime: the resources their registrars registered are disposed as
    /// kotlinc disposes them, and their class loader is closed. Stopping the host does the same.
    pub fn unload(&mut self) -> Result<(), HostError> {
        match self.exchange(&Request::Unload)? {
            Reply::Unloaded => Ok(()),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("unload")),
        }
    }

    /// Opens the compilation's session: kotlinc's JVM frontend and fir2ir run over `request`'s
    /// classpath with no sources, as kotlinc starts a compilation, so IR plugins find the build's
    /// declarations. The session open before is closed first. kotlinc's errors refuse the session,
    /// in kotlinc's words; its warnings go to stderr.
    pub fn open_session(&mut self, request: &SessionRequest) -> Result<(), HostError> {
        match self.exchange(&Request::OpenSession(request))? {
            Reply::SessionOpened => Ok(()),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("open-session")),
        }
    }

    /// Closes the open session, if any, disposing what kotlinc holds for it. Stopping the host does
    /// the same.
    pub fn close_session(&mut self) -> Result<(), HostError> {
        match self.exchange(&Request::CloseSession)? {
            Reply::SessionClosed => Ok(()),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("close-session")),
        }
    }

    /// Finds each of `identities` on the session's classpath through the plugin context IR plugins
    /// use, and returns it rendered as kotlinc renders IR. An identity that names no declaration, or
    /// more than one, fails the request by name.
    pub fn resolve(&mut self, identities: &[CallableIdentity]) -> Result<Vec<String>, HostError> {
        match self.exchange(&Request::Resolve(identities))? {
            Reply::Resolved(declarations) => Ok(declarations),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("resolve")),
        }
    }

    /// Builds `module`'s IR in the open session, as kotlinc's fir2ir builds a module's sources, runs
    /// the loaded plugins' IR generation extensions over it, in registration order, with the
    /// session's plugin context, and returns the module they left. A session builds one module: a
    /// second one in the same session is refused, and so is IR the host cannot build, by what it is.
    /// IR a plugin produced that the plugin IR does not cover refuses the module by what it is,
    /// rather than returning it without that IR.
    pub fn generate(&mut self, module: &ModuleIr) -> Result<ModuleIr, HostError> {
        match self.exchange(&Request::Generate(module))? {
            Reply::Generated(module) => Ok(module),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("generate")),
        }
    }

    /// Asks the loaded plugins' FIR status transformers, as kotlinc's status phase does, what
    /// each declaration in `headers` ends with, over a FIR session built from those headers alone.
    /// The answers are in the order the headers were sent; a declaration no transformer wants keeps
    /// what it was sent with. A predicate the host does not evaluate, or a change other than to
    /// modality or `override`, refuses the request by name.
    pub fn fir_statuses(&mut self, headers: &ModuleHeaders) -> Result<ModuleStatuses, HostError> {
        match self.exchange(&Request::FirStatus(headers))? {
            Reply::FirStatuses(statuses) => Ok(statuses),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("fir-status")),
        }
    }

    /// Runs the loaded plugins' FIR declaration generators over the declarations in `headers`, as
    /// sources of a kotlinc session over the open session's classpath, and returns every
    /// declaration they generated. A generated declaration krusty cannot carry refuses the request
    /// by name.
    pub fn fir_generate(
        &mut self,
        headers: &ModuleHeaders,
    ) -> Result<GeneratedDeclarations, HostError> {
        match self.exchange(&Request::FirGenerate(headers))? {
            Reply::FirGenerated(generated) => Ok(generated),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("fir-generate")),
        }
    }

    /// Records the declarations in `headers` as the sources of a kotlinc session over the open
    /// session's classpath, which [`Self::fir_sam_takes_receiver`] then asks. A session records its
    /// sources once.
    pub fn fir_sources(&mut self, headers: &ModuleHeaders) -> Result<(), HostError> {
        match self.exchange(&Request::FirSources(headers))? {
            Reply::FirSourcesOpened => Ok(()),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("fir-sources")),
        }
    }

    /// Asks the loaded plugins' FIR SAM conversion transformers whether the first parameter of the
    /// abstract function `method` of the interface `declaring` is a converted lambda's receiver.
    /// A function type krusty cannot apply refuses the request by name.
    pub fn fir_sam_takes_receiver(&mut self, converted: &ClassName) -> Result<bool, HostError> {
        match self.exchange(&Request::FirSam(converted))? {
            Reply::FirSamAnswer(takes_receiver) => Ok(takes_receiver),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("fir-sam")),
        }
    }

    /// Asks the loaded plugins' FIR assignment alterers whether an assignment to a `val` of the
    /// class `target` is the call `assign` on it. Any other statement refuses the request by name.
    pub fn fir_alters_assignment(
        &mut self,
        target: &ClassName,
        writable: bool,
    ) -> Result<bool, HostError> {
        match self.exchange(&Request::FirAssign(target, writable))? {
            Reply::FirAssignAnswer(alters) => Ok(alters),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("fir-assign")),
        }
    }

    /// Reads the definition of the script template `template`, a class on `classpath`, from its
    /// compilation configuration, as kotlinc's `-script-templates` does. The template's class loader
    /// is closed once the definition is read.
    pub fn script_definition(
        &mut self,
        classpath: &[String],
        template: &str,
    ) -> Result<ScriptTemplateDefinition, HostError> {
        let request = Request::ScriptDefinition {
            classpath,
            template,
        };
        match self.exchange(&request)? {
            Reply::ScriptDefined(definition) => Ok(definition),
            Reply::Failed(message) => Err(HostError::Plugin { message }),
            _ => Err(unexpected("script-definition")),
        }
    }

    /// The host process's id.
    pub fn id(&self) -> u32 {
        self.process.id()
    }

    fn exchange(&mut self, request: &Request) -> Result<Reply, HostError> {
        protocol::write_request(self.process.stdin(), request)
            .map_err(|error| self.process.failure(error))?;
        protocol::read_reply(self.process.stdout()).map_err(|error| self.process.failure(error))
    }
}

fn unexpected(request: &str) -> HostError {
    HostError::Protocol {
        detail: format!("the reply does not answer a {request} request"),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Instant;

    /// The release a fixture host greets with: an opaque token, since the handshake only compares it.
    const RELEASE: &str = "1.2.34";
    const GRACE: Duration = Duration::from_millis(300);

    /// The host's greeting for [`PROTOCOL`] and [`RELEASE`], formatted as `printf` octal escapes.
    fn hello() -> String {
        let mut payload = vec![0u8];
        payload.extend_from_slice(&PROTOCOL.to_be_bytes());
        payload.extend_from_slice(&(RELEASE.len() as u32).to_be_bytes());
        payload.extend_from_slice(RELEASE.as_bytes());
        let mut frame = (payload.len() as u32).to_be_bytes().to_vec();
        frame.extend_from_slice(&payload);
        frame.into_iter().map(|b| format!("\\{b:03o}")).collect()
    }

    /// A host that writes its pid to `pid_file`, greets, then runs `then` in the same process.
    fn fixture(then: &str, pid_file: &Path) -> Host {
        let mut command = Command::new("sh");
        command.arg("-c").arg(format!(
            "echo $$ > '{}'; printf '{}'; {then}",
            pid_file.display(),
            hello()
        ));
        Host::spawn(command, RELEASE, GRACE).unwrap()
    }

    #[test]
    fn a_host_on_another_kotlin_version_than_the_build_is_refused() {
        let pids = pid_file("other-version");
        let mut command = Command::new("sh");
        command.arg("-c").arg(format!(
            "echo $$ > '{}'; printf '{}'; exec sleep 600",
            pids.display(),
            hello()
        ));
        let error = Host::spawn(command, "1.2.33", GRACE).err();
        assert_eq!(
            error,
            Some(HostError::KotlinVersion {
                host: RELEASE.into(),
                build: "1.2.33".into()
            })
        );
        assert!(!exists(&pids));
    }

    fn pid_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("krusty-host-{name}-{}", std::process::id()))
    }

    /// Whether the process `pid` still exists, zombies included, which a reaped child is not.
    fn exists(pid_file: &Path) -> bool {
        let pid = std::fs::read_to_string(pid_file).unwrap();
        let alive = Path::new("/proc").join(pid.trim()).exists()
            || Command::new("kill")
                .args(["-0", pid.trim()])
                .status()
                .unwrap()
                .success();
        let _ = std::fs::remove_file(pid_file);
        alive
    }

    #[test]
    fn a_host_that_ignores_shutdown_is_killed_after_the_grace_interval() {
        let pids = pid_file("ignores-shutdown");
        // Never reads its stdin and never exits on its own, like a JVM a plugin thread keeps alive.
        let host = fixture("exec sleep 600", &pids);
        let started = Instant::now();
        drop(host);
        let took = started.elapsed();
        assert!(took >= GRACE && took < GRACE * 4, "{took:?}");
        assert!(!exists(&pids));
    }

    #[test]
    fn a_host_that_drops_its_connection_but_stays_alive_is_stopped_and_reported() {
        let pids = pid_file("drops-connection");
        let mut host = fixture("exec sleep 600 <&- >&-", &pids);
        let started = Instant::now();
        let error = host.load(&[], &[]).unwrap_err();
        let took = started.elapsed();
        assert_eq!(
            error,
            HostError::Exited {
                status: "it did not exit within 0.3 s and was stopped".into()
            }
        );
        assert!(took >= GRACE && took < GRACE * 4, "{took:?}");
        drop(host);
        assert!(!exists(&pids));
    }

    #[test]
    fn a_host_that_exits_on_shutdown_is_not_waited_on() {
        let pids = pid_file("exits");
        let host = fixture("exec cat > /dev/null", &pids);
        let started = Instant::now();
        drop(host);
        assert!(started.elapsed() < GRACE, "{:?}", started.elapsed());
        assert!(!exists(&pids));
    }
}
