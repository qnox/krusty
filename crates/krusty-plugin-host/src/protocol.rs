//! The messages krusty and the host exchange over the host's stdin and stdout.
//!
//! Each message is one frame: a big-endian `u32` payload length, then the payload, whose first byte
//! is the message's tag. Strings are a `u32` byte length and UTF-8; lists are a `u32` count and the
//! elements. The host's side is `adapter/`; keep the two in step and bump [`PROTOCOL`] on any
//! change.

use std::io::{self, Read, Write};

use krusty_plugin_api::ir::{
    CallableIdentity, CallableKind, ClassName, Classifier, ModuleIr, TypeArgument, TypeIdentity,
    TypeParameterOwner,
};

use crate::fir::{GeneratedDeclarations, ModuleHeaders, ModuleStatuses};
use crate::script_template::{ScriptTemplateDefinition, ScriptType};
use crate::session::SessionRequest;

mod fir;
mod module_ir;

pub(crate) const PROTOCOL: u32 = 34;

const HELLO: u8 = 0;
const LOAD: u8 = 1;
const LOADED: u8 = 2;
const FAILED: u8 = 3;
pub(crate) const SHUTDOWN: u8 = 4;
const UNLOAD: u8 = 5;
const UNLOADED: u8 = 6;
const OPEN_SESSION: u8 = 7;
const SESSION_OPENED: u8 = 8;
const CLOSE_SESSION: u8 = 9;
const SESSION_CLOSED: u8 = 10;
const RESOLVE: u8 = 11;
const RESOLVED: u8 = 12;
const GENERATE: u8 = 13;
const GENERATED: u8 = 14;
const SCRIPT_DEFINITION: u8 = 15;
const SCRIPT_DEFINED: u8 = 16;
const FIR_STATUS: u8 = 17;
const FIR_STATUSES: u8 = 18;
const FIR_GENERATE: u8 = 19;
const FIR_GENERATED: u8 = 20;
const FIR_SOURCES: u8 = 21;
const FIR_SOURCES_OPENED: u8 = 22;
const FIR_SAM: u8 = 23;
const FIR_SAM_ANSWER: u8 = 24;
const FIR_ASSIGN: u8 = 25;
const FIR_ASSIGN_ANSWER: u8 = 26;

/// A frame larger than this is a broken stream, not a message.
const MAX_FRAME: u32 = 1 << 30;

/// What the host sends first, before any request.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Hello {
    pub protocol: u32,
    /// `KotlinCompilerVersion.VERSION` of the compiler the host loaded.
    pub kotlin_version: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Request<'a> {
    /// Load a plugin classpath with optional registrar allowlist and `-P` option values,
    /// replacing what was loaded.
    Load {
        entries: &'a [String],
        registrars: &'a [String],
        options: &'a [String],
    },
    /// End the loaded plugins' lifetime: dispose their resources and close their class loader.
    Unload,
    /// Open a compilation's session, replacing the one open.
    OpenSession(&'a SessionRequest),
    CloseSession,
    /// Find declarations on the session's classpath.
    Resolve(&'a [CallableIdentity]),
    /// Build the module's IR in the session, run the loaded plugins' IR generation over it, and send
    /// back the module they left.
    Generate(&'a ModuleIr),
    /// Run the loaded plugins' FIR status transformers over classes krusty resolved.
    FirStatus(&'a ModuleHeaders),
    /// Run the loaded plugins' FIR declaration generators over the declarations krusty resolved,
    /// against the open session's classpath.
    FirGenerate(&'a ModuleHeaders),
    FirSources(&'a ModuleHeaders),
    FirSam(&'a ClassName),
    FirAssign(&'a ClassName, bool),
    /// Read a script template's definition from its compilation configuration.
    ScriptDefinition {
        classpath: &'a [String],
        template: &'a str,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Loaded(Vec<LoadedPlugin>),
    Unloaded,
    SessionOpened,
    SessionClosed,
    /// Each resolved declaration rendered as kotlinc renders IR, in request order.
    Resolved(Vec<String>),
    /// The module the plugins' IR generation left.
    Generated(ModuleIr),
    /// What the headers sent ended with.
    FirStatuses(ModuleStatuses),
    /// Every declaration the plugins' FIR generators made.
    FirGenerated(GeneratedDeclarations),
    FirSourcesOpened,
    FirSamAnswer(bool),
    FirAssignAnswer(bool),
    ScriptDefined(ScriptTemplateDefinition),
    /// The request failed in the host; the message says why, as kotlinc would.
    Failed(String),
}

/// One registrar a plugin classpath declared, after it registered its extensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedPlugin {
    /// The registrar's class.
    pub registrar: String,
    pub plugin_id: String,
    pub supports_k2: bool,
    /// Each extension point the plugin registered extensions for, by kotlinc's name for it, with how
    /// many, in registration order.
    pub extensions: Vec<(String, u32)>,
    /// Each FIR extension the plugin's FIR registrars configure, by the name of the extension class
    /// kotlinc registers it under (`FirDeclarationGenerationExtension`, ...), with how many
    /// factories, in registration order. This is what a plugin asks of the FIR phases, which the
    /// extension-point counts above do not break down: they name only the registrar.
    pub fir_extensions: Vec<(String, u32)>,
}

pub(crate) fn write_request(out: &mut impl Write, request: &Request) -> io::Result<()> {
    let mut payload = Vec::new();
    match request {
        Request::Load {
            entries,
            registrars,
            options,
        } => {
            payload.push(LOAD);
            put_list(&mut payload, entries, |payload, entry| {
                put_str(payload, entry)
            });
            put_list(&mut payload, registrars, |payload, registrar| {
                put_str(payload, registrar)
            });
            put_list(&mut payload, options, |payload, option| {
                put_str(payload, option)
            });
        }
        Request::Unload => payload.push(UNLOAD),
        Request::OpenSession(session) => {
            payload.push(OPEN_SESSION);
            let classpath = session
                .classpath
                .iter()
                .map(|entry| utf8(entry))
                .collect::<io::Result<Vec<_>>>()?;
            put_list(&mut payload, &classpath, |payload, entry| {
                put_str(payload, entry)
            });
            put_str(&mut payload, utf8(&session.jdk_home)?);
            put_str(&mut payload, &session.module_name);
            put_str(&mut payload, &session.language_version);
            put_str(&mut payload, &session.api_version);
            put_str(&mut payload, &session.jvm_target);
        }
        Request::CloseSession => payload.push(CLOSE_SESSION),
        Request::Resolve(identities) => {
            payload.push(RESOLVE);
            put_list(&mut payload, identities, put_callable);
        }
        Request::Generate(module) => {
            payload.push(GENERATE);
            module_ir::put_module(&mut payload, module);
        }
        Request::FirStatus(headers) => {
            payload.push(FIR_STATUS);
            fir::put_headers(&mut payload, headers);
        }
        Request::FirGenerate(headers) => {
            payload.push(FIR_GENERATE);
            fir::put_headers(&mut payload, headers);
        }
        Request::FirSources(headers) => {
            payload.push(FIR_SOURCES);
            fir::put_headers(&mut payload, headers);
        }
        Request::FirSam(converted) => {
            payload.push(FIR_SAM);
            put_class_name(&mut payload, converted);
        }
        Request::FirAssign(target, writable) => {
            payload.push(FIR_ASSIGN);
            put_class_name(&mut payload, target);
            payload.push(u8::from(*writable));
        }
        Request::ScriptDefinition {
            classpath,
            template,
        } => {
            payload.push(SCRIPT_DEFINITION);
            put_list(&mut payload, classpath, |payload, entry| {
                put_str(payload, entry)
            });
            put_str(&mut payload, template);
        }
    }
    write_frame(out, &payload)
}

pub(crate) fn read_hello(input: &mut impl Read) -> io::Result<Hello> {
    let frame = read_frame(input)?;
    let mut payload = Payload(&frame);
    match payload.byte()? {
        HELLO => Ok(Hello {
            protocol: payload.u32()?,
            kotlin_version: payload.string()?,
        }),
        tag => Err(malformed(format!(
            "expected the host's greeting, got message {tag}"
        ))),
    }
}

pub(crate) fn read_reply(input: &mut impl Read) -> io::Result<Reply> {
    let frame = read_frame(input)?;
    let mut payload = Payload(&frame);
    match payload.byte()? {
        LOADED => {
            let plugins = payload.list(|payload| {
                Ok(LoadedPlugin {
                    registrar: payload.string()?,
                    plugin_id: payload.string()?,
                    supports_k2: payload.byte()? != 0,
                    extensions: payload.list(|payload| Ok((payload.string()?, payload.u32()?)))?,
                    fir_extensions: payload
                        .list(|payload| Ok((payload.string()?, payload.u32()?)))?,
                })
            })?;
            Ok(Reply::Loaded(plugins))
        }
        UNLOADED => Ok(Reply::Unloaded),
        SESSION_OPENED => Ok(Reply::SessionOpened),
        SESSION_CLOSED => Ok(Reply::SessionClosed),
        RESOLVED => Ok(Reply::Resolved(payload.list(|payload| payload.string())?)),
        GENERATED => Ok(Reply::Generated(module_ir::read_module(&mut payload)?)),
        FIR_STATUSES => Ok(Reply::FirStatuses(fir::read_statuses(&mut payload)?)),
        FIR_GENERATED => Ok(Reply::FirGenerated(fir::read_generated(&mut payload)?)),
        FIR_SOURCES_OPENED => Ok(Reply::FirSourcesOpened),
        FIR_SAM_ANSWER => Ok(Reply::FirSamAnswer(payload.byte()? != 0)),
        FIR_ASSIGN_ANSWER => Ok(Reply::FirAssignAnswer(payload.byte()? != 0)),
        SCRIPT_DEFINED => Ok(Reply::ScriptDefined(ScriptTemplateDefinition {
            file_extension: payload.string()?,
            base_class: if payload.byte()? != 0 {
                Some(script_type(&mut payload)?)
            } else {
                None
            },
            constructor_parameters: payload
                .list(|payload| Ok((payload.string()?, script_type(payload)?)))?,
            implicit_receivers: payload.list(script_type)?,
            provided_properties: payload
                .list(|payload| Ok((payload.string()?, script_type(payload)?)))?,
            default_imports: payload.list(|payload| payload.string())?,
            is_standalone: payload.byte()? != 0,
            other_keys: payload.list(|payload| payload.string())?,
        })),
        FAILED => Ok(Reply::Failed(payload.string()?)),
        tag => Err(malformed(format!("unknown reply {tag}"))),
    }
}

fn script_type(payload: &mut Payload) -> io::Result<ScriptType> {
    Ok(ScriptType {
        name: payload.string()?,
        nullable: payload.byte()? != 0,
        arguments: payload.list(script_type)?,
    })
}

pub(crate) fn write_frame(out: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let length = u32::try_from(payload.len()).map_err(|_| malformed("a frame over 4 GB".into()))?;
    out.write_all(&length.to_be_bytes())?;
    out.write_all(payload)?;
    out.flush()
}

pub(crate) fn read_frame(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0u8; 4];
    input.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length);
    if length > MAX_FRAME {
        return Err(malformed(format!("a frame of {length} bytes")));
    }
    let mut frame = vec![0u8; length as usize];
    input.read_exact(&mut frame)?;
    Ok(frame)
}

/// A path as the host reads it. kotlinc takes paths as strings, so one that is not UTF-8 cannot be
/// passed on unchanged.
pub(crate) fn utf8(path: &std::path::Path) -> io::Result<&str> {
    path.to_str().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a UTF-8 path", path.display()),
        )
    })
}

fn put_callable(payload: &mut Vec<u8>, identity: &CallableIdentity) {
    match &identity.kind {
        CallableKind::Function { .. } => payload.push(0),
        CallableKind::Property { .. } => payload.push(1),
        CallableKind::Constructor => payload.push(2),
        CallableKind::PropertySetter { .. } => payload.push(3),
    }
    put_str(payload, &identity.package);
    put_list(payload, &identity.classes, |payload, class| {
        put_str(payload, class)
    });
    match &identity.kind {
        CallableKind::Function { name }
        | CallableKind::Property { name }
        | CallableKind::PropertySetter { name } => put_str(payload, name),
        CallableKind::Constructor => {}
    }
    payload.extend_from_slice(&identity.type_parameters.to_be_bytes());
    put_list(payload, &identity.context_parameters, put_type);
    match &identity.extension_receiver {
        Some(receiver) => {
            payload.push(1);
            put_type(payload, receiver);
        }
        None => payload.push(0),
    }
    put_list(payload, &identity.value_parameters, put_type);
}

fn put_class_name(payload: &mut Vec<u8>, class: &ClassName) {
    put_str(payload, &class.package);
    put_list(payload, &class.classes, |payload, name| {
        put_str(payload, name)
    });
}

fn put_type(payload: &mut Vec<u8>, ty: &TypeIdentity) {
    match &ty.classifier {
        Classifier::Class { class, arguments } => {
            payload.push(0);
            put_class_name(payload, class);
            put_list(payload, arguments, put_argument);
        }
        Classifier::TypeParameter {
            owner,
            index,
            definitely_non_null,
        } => {
            payload.push(1);
            match owner {
                TypeParameterOwner::Callable => payload.push(0),
                TypeParameterOwner::Class(class) => {
                    payload.push(1);
                    put_class_name(payload, class);
                }
            }
            payload.extend_from_slice(&index.to_be_bytes());
            payload.push(u8::from(*definitely_non_null));
        }
    }
    payload.push(u8::from(ty.nullable));
    put_list(payload, &ty.annotations, put_class_name);
}

fn put_argument(payload: &mut Vec<u8>, argument: &TypeArgument) {
    let (tag, ty) = match argument {
        TypeArgument::Star => (0, None),
        TypeArgument::Invariant(ty) => (1, Some(ty)),
        TypeArgument::In(ty) => (2, Some(ty)),
        TypeArgument::Out(ty) => (3, Some(ty)),
    };
    payload.push(tag);
    if let Some(ty) = ty {
        put_type(payload, ty);
    }
}

fn read_callable(payload: &mut Payload) -> io::Result<CallableIdentity> {
    let tag = payload.byte()?;
    let package = payload.string()?;
    let classes = payload.list(|payload| payload.string())?;
    let kind = match tag {
        0 => CallableKind::Function {
            name: payload.string()?,
        },
        1 => CallableKind::Property {
            name: payload.string()?,
        },
        2 => CallableKind::Constructor,
        3 => CallableKind::PropertySetter {
            name: payload.string()?,
        },
        tag => return Err(malformed(format!("unknown callable kind {tag}"))),
    };
    Ok(CallableIdentity {
        kind,
        package,
        classes,
        type_parameters: payload.u32()?,
        context_parameters: payload.list(read_type)?,
        extension_receiver: match payload.byte()? {
            0 => None,
            _ => Some(read_type(payload)?),
        },
        value_parameters: payload.list(read_type)?,
    })
}

fn read_class_name(payload: &mut Payload) -> io::Result<ClassName> {
    Ok(ClassName {
        package: payload.string()?,
        classes: payload.list(|payload| payload.string())?,
    })
}

fn read_type(payload: &mut Payload) -> io::Result<TypeIdentity> {
    let classifier = match payload.byte()? {
        0 => Classifier::Class {
            class: read_class_name(payload)?,
            arguments: payload.list(read_argument)?,
        },
        1 => {
            let owner = match payload.byte()? {
                0 => TypeParameterOwner::Callable,
                1 => TypeParameterOwner::Class(read_class_name(payload)?),
                tag => return Err(malformed(format!("unknown type parameter owner {tag}"))),
            };
            Classifier::TypeParameter {
                owner,
                index: payload.u32()?,
                definitely_non_null: payload.byte()? != 0,
            }
        }
        tag => return Err(malformed(format!("unknown type kind {tag}"))),
    };
    Ok(TypeIdentity {
        classifier,
        nullable: payload.byte()? != 0,
        annotations: payload.list(read_class_name)?,
    })
}

fn read_argument(payload: &mut Payload) -> io::Result<TypeArgument> {
    Ok(match payload.byte()? {
        0 => TypeArgument::Star,
        1 => TypeArgument::Invariant(read_type(payload)?),
        2 => TypeArgument::In(read_type(payload)?),
        3 => TypeArgument::Out(read_type(payload)?),
        tag => return Err(malformed(format!("unknown type argument kind {tag}"))),
    })
}

pub(crate) fn put_str(payload: &mut Vec<u8>, value: &str) {
    payload.extend_from_slice(&(value.len() as u32).to_be_bytes());
    payload.extend_from_slice(value.as_bytes());
}

pub(crate) fn put_list<T>(
    payload: &mut Vec<u8>,
    items: &[T],
    mut put: impl FnMut(&mut Vec<u8>, &T),
) {
    payload.extend_from_slice(&(items.len() as u32).to_be_bytes());
    for item in items {
        put(payload, item);
    }
}

pub(crate) struct Payload<'a>(pub(crate) &'a [u8]);

impl Payload<'_> {
    fn take(&mut self, n: usize) -> io::Result<&[u8]> {
        if self.0.len() < n {
            return Err(malformed("a message ends early".into()));
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    pub(crate) fn byte(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub(crate) fn u16(&mut self) -> io::Result<u16> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    pub(crate) fn i16(&mut self) -> io::Result<i16> {
        let bytes = self.take(2)?;
        Ok(i16::from_be_bytes([bytes[0], bytes[1]]))
    }

    pub(crate) fn u32(&mut self) -> io::Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(crate) fn i32(&mut self) -> io::Result<i32> {
        let bytes = self.take(4)?;
        Ok(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(crate) fn u64(&mut self) -> io::Result<u64> {
        let bytes = self.take(8)?;
        let mut value = [0u8; 8];
        value.copy_from_slice(bytes);
        Ok(u64::from_be_bytes(value))
    }

    pub(crate) fn i64(&mut self) -> io::Result<i64> {
        let bytes = self.take(8)?;
        let mut value = [0u8; 8];
        value.copy_from_slice(bytes);
        Ok(i64::from_be_bytes(value))
    }

    pub(crate) fn string(&mut self) -> io::Result<String> {
        let length = self.u32()? as usize;
        String::from_utf8(self.take(length)?.to_vec())
            .map_err(|_| malformed("a string that is not UTF-8".into()))
    }

    pub(crate) fn list<T>(
        &mut self,
        mut element: impl FnMut(&mut Self) -> io::Result<T>,
    ) -> io::Result<Vec<T>> {
        let count = self.u32()?;
        (0..count).map(|_| element(self)).collect()
    }
}

pub(crate) fn malformed(detail: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_load_request_is_framed_strings_in_order() {
        let mut bytes = Vec::new();
        let entries = ["a.jar".to_string()];
        let options = ["plugin:p:k=v".to_string()];
        write_request(
            &mut bytes,
            &Request::Load {
                entries: &entries,
                registrars: &[],
                options: &options,
            },
        )
        .unwrap();
        let mut expected = vec![0, 0, 0, 38, LOAD, 0, 0, 0, 1, 0, 0, 0, 5];
        expected.extend_from_slice(b"a.jar");
        expected.extend_from_slice(&[0, 0, 0, 0]);
        expected.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 12]);
        expected.extend_from_slice(b"plugin:p:k=v");
        assert_eq!(bytes, expected);
    }

    #[test]
    fn a_resolve_request_frames_each_identity_in_signature_order() {
        let any = TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: "kotlin".into(),
                    classes: vec!["Any".into()],
                },
                arguments: vec![TypeArgument::Star],
            },
            nullable: true,
            annotations: Vec::new(),
        };
        let identity = CallableIdentity {
            kind: CallableKind::Function {
                name: "println".into(),
            },
            package: "kotlin.io".into(),
            classes: Vec::new(),
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: vec![any],
        };
        let mut bytes = Vec::new();
        write_request(&mut bytes, &Request::Resolve(&[identity])).unwrap();
        let mut payload = vec![RESOLVE, 0, 0, 0, 1, 0];
        put_str(&mut payload, "kotlin.io");
        payload.extend_from_slice(&[0, 0, 0, 0]);
        put_str(&mut payload, "println");
        // No type parameters, no context parameters, no extension receiver, one value parameter.
        payload.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        put_str(&mut payload, "kotlin");
        payload.extend_from_slice(&[0, 0, 0, 1]);
        put_str(&mut payload, "Any");
        // One star argument, nullable, no annotations.
        payload.extend_from_slice(&[0, 0, 0, 1, 0, 1, 0, 0, 0, 0]);
        let mut expected = (payload.len() as u32).to_be_bytes().to_vec();
        expected.extend_from_slice(&payload);
        assert_eq!(bytes, expected);
    }

    #[test]
    fn a_type_parameter_is_framed_with_the_declaration_that_owns_it() {
        let parameter = |owner| TypeIdentity {
            classifier: Classifier::TypeParameter {
                owner,
                index: 1,
                definitely_non_null: true,
            },
            nullable: false,
            annotations: Vec::new(),
        };
        let mut callable = Vec::new();
        put_type(&mut callable, &parameter(TypeParameterOwner::Callable));
        assert_eq!(callable, [1, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0]);
        let mut class = Vec::new();
        put_type(
            &mut class,
            &parameter(TypeParameterOwner::Class(ClassName {
                package: "a".into(),
                classes: vec!["Outer".into()],
            })),
        );
        let mut expected = vec![1, 1];
        put_str(&mut expected, "a");
        expected.extend_from_slice(&[0, 0, 0, 1]);
        put_str(&mut expected, "Outer");
        // The index, definitely non-null, then not nullable, with no annotations.
        expected.extend_from_slice(&[0, 0, 0, 1, 1, 0, 0, 0, 0, 0]);
        assert_eq!(class, expected);
    }

    #[test]
    #[cfg(unix)]
    fn a_session_over_a_path_that_is_not_utf8_is_refused_before_it_is_sent() {
        use std::os::unix::ffi::OsStrExt;
        let request = SessionRequest {
            classpath: vec![std::ffi::OsStr::from_bytes(b"/lib/\xff.jar").into()],
            jdk_home: "/jdk".into(),
            module_name: "main".into(),
            language_version: "2.4".into(),
            api_version: "2.4".into(),
            jvm_target: "1.8".into(),
        };
        let mut bytes = Vec::new();
        let error = write_request(&mut bytes, &Request::OpenSession(&request)).unwrap_err();
        assert_eq!(
            (error.kind(), error.to_string(), bytes),
            (
                io::ErrorKind::InvalidInput,
                "/lib/\u{FFFD}.jar is not a UTF-8 path".to_string(),
                Vec::new()
            )
        );
    }

    #[test]
    fn a_loaded_reply_reads_back_every_field() {
        let mut payload = vec![LOADED];
        payload.extend_from_slice(&1u32.to_be_bytes());
        put_str(&mut payload, "org.example.Registrar");
        put_str(&mut payload, "org.example");
        payload.push(1);
        payload.extend_from_slice(&1u32.to_be_bytes());
        put_str(&mut payload, "org.jetbrains.kotlin.irGenerationExtension");
        payload.extend_from_slice(&2u32.to_be_bytes());
        payload.extend_from_slice(&1u32.to_be_bytes());
        put_str(
            &mut payload,
            "org.jetbrains.kotlin.fir.extensions.FirDeclarationGenerationExtension",
        );
        payload.extend_from_slice(&3u32.to_be_bytes());
        let mut frame = Vec::new();
        write_frame(&mut frame, &payload).unwrap();
        assert_eq!(
            read_reply(&mut frame.as_slice()).unwrap(),
            Reply::Loaded(vec![LoadedPlugin {
                registrar: "org.example.Registrar".into(),
                plugin_id: "org.example".into(),
                supports_k2: true,
                extensions: vec![("org.jetbrains.kotlin.irGenerationExtension".into(), 2)],
                fir_extensions: vec![(
                    "org.jetbrains.kotlin.fir.extensions.FirDeclarationGenerationExtension".into(),
                    3
                )],
            }])
        );
    }

    #[test]
    fn a_fir_status_request_frames_each_header_in_field_order() {
        use crate::fir::{
            ClassHeader, ClassKind, MemberHeader, MemberKind, Modality, Modifiers, TopLevelHeader,
            Visibility,
        };
        let header = ClassHeader {
            name: ClassName {
                package: "demo".into(),
                classes: vec!["Service".into()],
            },
            local_name: Some(vec!["Service".into()]),
            kind: ClassKind::Interface,
            visibility: Visibility::Internal,
            modality: Some(Modality::Open),
            modifiers: Modifiers {
                companion: true,
                lateinit: true,
                ..Modifiers::default()
            },
            annotations: vec![],
            type_parameters: vec![],
            captured_type_parameters: vec![],
            supertypes: vec![],
            members: vec![MemberHeader {
                kind: MemberKind::Var,
                name: "run".into(),
                visibility: Visibility::Private,
                modality: None,
                is_override: true,
                modifiers: Modifiers::default(),
                annotations: vec![],
                type_parameters: vec![],
                context_parameters: vec![],
                receiver: None,
                parameters: vec![],
                ty: None,
            }],
        };
        let mut frame = Vec::new();
        let headers = ModuleHeaders {
            classes: vec![header],
            callables: vec![TopLevelHeader {
                package: "demo".into(),
                callable: MemberHeader {
                    kind: MemberKind::Function,
                    name: "top".into(),
                    visibility: Visibility::Public,
                    modality: None,
                    is_override: false,
                    modifiers: Modifiers::default(),
                    annotations: vec![],
                    type_parameters: vec![],
                    context_parameters: vec![],
                    receiver: None,
                    parameters: vec![],
                    ty: None,
                },
            }],
        };
        write_request(&mut frame, &Request::FirStatus(&headers)).unwrap();
        let mut expected = vec![FIR_STATUS, 0, 0, 0, 1];
        put_str(&mut expected, "demo");
        expected.extend_from_slice(&1u32.to_be_bytes());
        put_str(&mut expected, "Service");
        expected.push(1);
        expected.extend_from_slice(&1u32.to_be_bytes());
        put_str(&mut expected, "Service");
        // Interface, internal, open, then the first and eleventh modifier bits.
        expected.extend_from_slice(&[1, 1, 2, 0b100, 0b1]);
        // No annotations, type parameters, captured ones or supertypes, and one member.
        expected.extend_from_slice(&[0; 16]);
        expected.extend_from_slice(&[0, 0, 0, 1]);
        expected.push(2);
        put_str(&mut expected, "run");
        expected.extend_from_slice(&[3, 0, 1, 0, 0, 0, 0, 0, 0]);
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        expected.extend_from_slice(&1u32.to_be_bytes());
        put_str(&mut expected, "demo");
        expected.push(0);
        put_str(&mut expected, "top");
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0]);
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut framed = (expected.len() as u32).to_be_bytes().to_vec();
        framed.extend(expected);
        assert_eq!(frame, framed);
    }

    #[test]
    fn a_fir_statuses_reply_reads_each_class_and_its_members() {
        use crate::fir::{ClassStatus, MemberStatus, Modality};
        let payload = [
            FIR_STATUSES,
            0,
            0,
            0,
            1,
            2,
            0,
            0,
            0,
            2,
            2,
            0,
            0,
            1,
            0,
            0,
            0,
            1,
            1,
            0,
        ];
        let mut frame = Vec::new();
        write_frame(&mut frame, &payload).unwrap();
        assert_eq!(
            read_reply(&mut frame.as_slice()).unwrap(),
            Reply::FirStatuses(ModuleStatuses {
                classes: vec![ClassStatus {
                    modality: Some(Modality::Open),
                    members: vec![
                        MemberStatus {
                            modality: Some(Modality::Open),
                            is_override: false
                        },
                        MemberStatus {
                            modality: None,
                            is_override: true
                        },
                    ],
                }],
                callables: vec![MemberStatus {
                    modality: Some(Modality::Final),
                    is_override: false
                }],
            })
        );
    }

    #[test]
    fn a_load_request_frames_entries_registrars_and_options_in_order() {
        let entries = vec!["/a/plugin.jar".to_string()];
        let registrars = vec!["org.example.Registrar".to_string()];
        let options = vec!["plugin:org.example:k=v".to_string()];
        let mut frame = Vec::new();
        write_request(
            &mut frame,
            &Request::Load {
                entries: &entries,
                registrars: &registrars,
                options: &options,
            },
        )
        .unwrap();
        let mut expected_payload = vec![LOAD];
        expected_payload.extend_from_slice(&1u32.to_be_bytes());
        put_str(&mut expected_payload, "/a/plugin.jar");
        expected_payload.extend_from_slice(&1u32.to_be_bytes());
        put_str(&mut expected_payload, "org.example.Registrar");
        expected_payload.extend_from_slice(&1u32.to_be_bytes());
        put_str(&mut expected_payload, "plugin:org.example:k=v");
        let mut expected = (expected_payload.len() as u32).to_be_bytes().to_vec();
        expected.extend(expected_payload);
        assert_eq!(frame, expected);
    }

    #[test]
    fn a_truncated_message_is_an_error_not_a_panic() {
        let mut frame = Vec::new();
        write_frame(&mut frame, &[FAILED, 0, 0, 0, 9, b'x']).unwrap();
        let error = read_reply(&mut frame.as_slice()).unwrap_err();
        assert_eq!(
            (error.kind(), error.to_string()),
            (
                io::ErrorKind::InvalidData,
                "a message ends early".to_string()
            )
        );
    }
}
