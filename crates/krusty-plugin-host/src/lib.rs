//! Runs real kotlinc compiler-plugin jars (Compose, Metro, power-assert, any third-party plugin) for
//! krusty, in a JVM that loads `kotlin-compiler-embeddable` at the build's exact Kotlin version.
//!
//! This crate is a process adapter, not part of the compiler: the compiler never downloads and never
//! starts a JVM. A build driver calls [`provision`] only once a compilation actually requests a
//! plugin jar that krusty does not implement natively, so a build without one never touches a JVM.
//!
//! [`provision`] finds or fetches what the host runs on:
//! - a JDK: `JAVA_HOME`, then `java` on `PATH`, then krusty's cache, then a pinned Temurin download;
//! - the compiler's runtime classpath: krusty's cache, then a verified copy from the Gradle or Maven
//!   local cache, then a download from a Maven repository.
//!
//! Every downloaded or copied file is checked against a SHA-256 pinned in this crate, and every
//! download is announced with what it is and why it is needed.
//!
//! [`Host::start`] then runs the host on what was provisioned: a JVM with krusty's adapter
//! (`adapter/`, compiled once per Kotlin version by that version's compiler) in front of the
//! compiler, which loads plugin jars the way kotlinc's `-Xplugin` does, and opens a compilation's
//! session over the build's classpath, where IR plugins find the build's declarations.
//!
//! The host also reads a script template's definition ([`Host::script_definition`]): it loads the
//! template over the build's classpath and builds its compilation configuration as kotlinc's
//! `-script-templates` does, with the scripting libraries kotlinc's own `lib/` holds beside the
//! compiler.
//!
//! The crate runs KSP processors the same way ([`KspHost`]): [`provision_ksp`] finds the JDK and
//! KSP's API jar, and the host serves the processors krusty's own analysis of the module, with no
//! compiler in its JVM.

mod adapter;
mod artifacts;
mod download;
mod environment;
mod fir;
mod host;
mod install;
mod jdk;
mod ksp;
mod pins;
mod process;
mod protocol;
mod provision;
mod script_template;
mod session;

pub use download::{Curl, Fetcher};
pub use environment::{Environment, Platform};
pub use fir::{
    AnnotationHeader, AnnotationValue, CapturedTypeParameter, ClassHeader, ClassKind, ClassStatus,
    GeneratedCallable, GeneratedClass, GeneratedDeclarations, GeneratedMember, GeneratedTopLevel,
    MemberHeader, MemberKind, MemberStatus, Modality, Modifiers, ModuleHeaders, ModuleStatuses,
    ParameterHeader, TopLevelHeader, TypeParameterHeader, Variance, Visibility,
};
pub use host::{Host, HostError};
pub use ksp::{GeneratedKind, KspGenerated, KspHost, KspLoad, KspOutcome, KspOutputs};
pub use pins::{ArtifactPin, JdkPin, Pins};
pub use protocol::LoadedPlugin;
pub use provision::{
    provision, provision_artifact, provision_ksp, HostRuntime, KspRequest, KspRuntime,
    ProvisionError, Request, COMPILER_MIN_JAVA,
};
pub use script_template::{ScriptTemplateDefinition, ScriptType};
pub use session::SessionRequest;
