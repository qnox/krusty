//! How [`ClassHeader`]s are framed to the host, read in `adapter/FirHeaders.kt`, and what it
//! answers with: the [`ClassStatus`]es, and the generated declarations of `adapter/FirGenerate.kt`.

use std::io;

use super::{malformed, put_list, put_str, put_type, read_class_name, read_type, Payload};
use crate::fir::{
    CapturedTypeParameter, ClassKind, ClassStatus, GeneratedCallable, GeneratedClass,
    GeneratedDeclarations, GeneratedMember, GeneratedTopLevel, MemberHeader, MemberKind,
    MemberStatus, Modality, Modifiers, ModuleHeaders, ModuleStatuses, ParameterHeader,
    TypeParameterHeader, Variance, Visibility,
};
use krusty_plugin_api::ir::{ClassName, TypeIdentity};

pub(super) fn put_headers(payload: &mut Vec<u8>, headers: &ModuleHeaders) {
    put_list(payload, &headers.classes, |payload, header| {
        put_class(payload, &header.name);
        payload.push(u8::from(header.local_name.is_some()));
        if let Some(names) = &header.local_name {
            put_list(payload, names, |payload, name| put_str(payload, name));
        }
        payload.push(match header.kind {
            ClassKind::Class => 0,
            ClassKind::Interface => 1,
            ClassKind::Object => 2,
            ClassKind::Enum => 3,
            ClassKind::Annotation => 4,
            ClassKind::AnonymousObject => 5,
        });
        put_visibility(payload, header.visibility);
        put_modality(payload, header.modality);
        put_list(payload, &header.annotations, put_class);
        put_list(payload, &header.type_parameters, put_type_parameter);
        put_list(payload, &header.captured_type_parameters, put_captured);
        put_list(payload, &header.supertypes, put_type);
        put_list(payload, &header.members, put_member);
    });
    put_list(payload, &headers.callables, |payload, header| {
        put_str(payload, &header.package);
        put_member(payload, &header.callable);
    });
}

fn put_member(payload: &mut Vec<u8>, member: &MemberHeader) {
    payload.push(match member.kind {
        MemberKind::Function => 0,
        MemberKind::Val => 1,
        MemberKind::Var => 2,
        MemberKind::PrimaryConstructor => 3,
        MemberKind::SecondaryConstructor => 4,
    });
    put_str(payload, &member.name);
    put_visibility(payload, member.visibility);
    put_modality(payload, member.modality);
    payload.push(u8::from(member.is_override));
    put_list(payload, &member.annotations, put_class);
    put_list(payload, &member.type_parameters, put_type_parameter);
    put_list(payload, &member.context_parameters, put_parameter);
    put_optional_type(payload, member.receiver.as_ref());
    put_list(payload, &member.parameters, put_parameter);
    put_optional_type(payload, member.ty.as_ref());
}

fn put_type_parameter(payload: &mut Vec<u8>, parameter: &TypeParameterHeader) {
    put_str(payload, &parameter.name);
    payload.push(match parameter.variance {
        Variance::Invariant => 0,
        Variance::In => 1,
        Variance::Out => 2,
    });
    payload.push(u8::from(parameter.reified));
    put_list(payload, &parameter.bounds, put_type);
}

fn put_captured(payload: &mut Vec<u8>, captured: &CapturedTypeParameter) {
    match captured {
        CapturedTypeParameter::Class { owner, index } => {
            payload.push(0);
            put_class(payload, owner);
            payload.extend_from_slice(&index.to_be_bytes());
        }
        CapturedTypeParameter::Callable(parameter) => {
            payload.push(1);
            put_type_parameter(payload, parameter);
        }
    }
}

fn put_parameter(payload: &mut Vec<u8>, parameter: &ParameterHeader) {
    put_str(payload, &parameter.name);
    put_type(payload, &parameter.ty);
    payload.push(u8::from(parameter.vararg));
    payload.push(u8::from(parameter.has_default));
    put_list(payload, &parameter.annotations, put_class);
}

fn put_optional_type(payload: &mut Vec<u8>, ty: Option<&TypeIdentity>) {
    payload.push(u8::from(ty.is_some()));
    if let Some(ty) = ty {
        put_type(payload, ty);
    }
}

fn put_visibility(payload: &mut Vec<u8>, visibility: Visibility) {
    payload.push(match visibility {
        Visibility::Public => 0,
        Visibility::Internal => 1,
        Visibility::Protected => 2,
        Visibility::Private => 3,
        Visibility::Local => 4,
    });
}

fn put_class(payload: &mut Vec<u8>, class: &ClassName) {
    put_str(payload, &class.package);
    put_list(payload, &class.classes, |payload, name| {
        put_str(payload, name)
    });
}

fn put_modality(payload: &mut Vec<u8>, modality: Option<Modality>) {
    payload.push(match modality {
        None => 0,
        Some(Modality::Final) => 1,
        Some(Modality::Open) => 2,
        Some(Modality::Abstract) => 3,
        Some(Modality::Sealed) => 4,
    });
}

fn read_modality(payload: &mut Payload) -> io::Result<Option<Modality>> {
    Ok(match payload.byte()? {
        0 => None,
        1 => Some(Modality::Final),
        2 => Some(Modality::Open),
        3 => Some(Modality::Abstract),
        4 => Some(Modality::Sealed),
        tag => return Err(malformed(format!("unknown modality {tag}"))),
    })
}

pub(super) fn read_statuses(payload: &mut Payload) -> io::Result<ModuleStatuses> {
    let classes = payload.list(|payload| {
        Ok(ClassStatus {
            modality: read_modality(payload)?,
            members: payload.list(read_member_status)?,
        })
    })?;
    Ok(ModuleStatuses {
        classes,
        callables: payload.list(read_member_status)?,
    })
}

fn read_member_status(payload: &mut Payload) -> io::Result<MemberStatus> {
    Ok(MemberStatus {
        modality: read_modality(payload)?,
        is_override: read_flag(payload)?,
    })
}

pub(super) fn read_generated(payload: &mut Payload) -> io::Result<GeneratedDeclarations> {
    Ok(GeneratedDeclarations {
        classes: payload.list(read_generated_class)?,
        members: payload.list(|payload| {
            Ok(GeneratedMember {
                owner: read_class_name(payload)?,
                callable: read_generated_callable(payload)?,
            })
        })?,
        callables: payload.list(|payload| {
            Ok(GeneratedTopLevel {
                package: payload.string()?,
                callable: read_generated_callable(payload)?,
            })
        })?,
    })
}

fn read_generated_class(payload: &mut Payload) -> io::Result<GeneratedClass> {
    Ok(GeneratedClass {
        name: read_class_name(payload)?,
        kind: match payload.byte()? {
            0 => ClassKind::Class,
            1 => ClassKind::Interface,
            2 => ClassKind::Object,
            3 => ClassKind::Enum,
            4 => ClassKind::Annotation,
            tag => return Err(malformed(format!("unknown class kind {tag}"))),
        },
        visibility: read_visibility(payload)?,
        modality: read_modality(payload)?,
        modifiers: read_modifiers(payload)?,
        annotations: payload.list(read_class_name)?,
        type_parameters: payload.list(read_type_parameter)?,
        captured_type_parameters: payload.list(read_captured)?,
        supertypes: payload.list(read_type)?,
        members: payload.list(read_generated_callable)?,
        generated_by: payload.string()?,
    })
}

fn read_generated_callable(payload: &mut Payload) -> io::Result<GeneratedCallable> {
    Ok(GeneratedCallable {
        header: read_member(payload)?,
        modifiers: read_modifiers(payload)?,
        generated_by: payload.string()?,
    })
}

fn read_member(payload: &mut Payload) -> io::Result<MemberHeader> {
    Ok(MemberHeader {
        kind: match payload.byte()? {
            0 => MemberKind::Function,
            1 => MemberKind::Val,
            2 => MemberKind::Var,
            3 => MemberKind::PrimaryConstructor,
            4 => MemberKind::SecondaryConstructor,
            tag => return Err(malformed(format!("unknown member kind {tag}"))),
        },
        name: payload.string()?,
        visibility: read_visibility(payload)?,
        modality: read_modality(payload)?,
        is_override: read_flag(payload)?,
        annotations: payload.list(read_class_name)?,
        type_parameters: payload.list(read_type_parameter)?,
        context_parameters: payload.list(read_parameter)?,
        receiver: read_optional_type(payload)?,
        parameters: payload.list(read_parameter)?,
        ty: read_optional_type(payload)?,
    })
}

fn read_type_parameter(payload: &mut Payload) -> io::Result<TypeParameterHeader> {
    Ok(TypeParameterHeader {
        name: payload.string()?,
        variance: match payload.byte()? {
            0 => Variance::Invariant,
            1 => Variance::In,
            2 => Variance::Out,
            tag => return Err(malformed(format!("unknown variance {tag}"))),
        },
        reified: read_flag(payload)?,
        bounds: payload.list(read_type)?,
    })
}

fn read_captured(payload: &mut Payload) -> io::Result<CapturedTypeParameter> {
    Ok(match payload.byte()? {
        0 => CapturedTypeParameter::Class {
            owner: read_class_name(payload)?,
            index: payload.u32()?,
        },
        1 => CapturedTypeParameter::Callable(read_type_parameter(payload)?),
        tag => return Err(malformed(format!("unknown captured type parameter {tag}"))),
    })
}

fn read_parameter(payload: &mut Payload) -> io::Result<ParameterHeader> {
    Ok(ParameterHeader {
        name: payload.string()?,
        ty: read_type(payload)?,
        vararg: read_flag(payload)?,
        has_default: read_flag(payload)?,
        annotations: payload.list(read_class_name)?,
    })
}

fn read_optional_type(payload: &mut Payload) -> io::Result<Option<TypeIdentity>> {
    Ok(if read_flag(payload)? {
        Some(read_type(payload)?)
    } else {
        None
    })
}

fn read_visibility(payload: &mut Payload) -> io::Result<Visibility> {
    Ok(match payload.byte()? {
        0 => Visibility::Public,
        1 => Visibility::Internal,
        2 => Visibility::Protected,
        3 => Visibility::Private,
        4 => Visibility::Local,
        tag => return Err(malformed(format!("unknown visibility {tag}"))),
    })
}

/// The bits `writeModifiers` sets, in field order.
fn read_modifiers(payload: &mut Payload) -> io::Result<Modifiers> {
    let bits = u16::from_be_bytes([payload.byte()?, payload.byte()?]);
    let set = |bit: u16| bits & (1 << bit) != 0;
    Ok(Modifiers {
        companion: set(0),
        inner: set(1),
        data: set(2),
        value: set(3),
        fun_interface: set(4),
        operator: set(5),
        infix: set(6),
        inline: set(7),
        suspend: set(8),
        const_val: set(9),
        lateinit: set(10),
    })
}

fn read_flag(payload: &mut Payload) -> io::Result<bool> {
    match payload.byte()? {
        0 => Ok(false),
        1 => Ok(true),
        tag => Err(malformed(format!("unknown flag {tag}"))),
    }
}
