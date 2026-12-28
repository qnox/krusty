//! How [`ClassHeader`]s are framed to the host and the [`ClassStatus`]es it answers with, read in
//! `adapter/FirHeaders.kt`.

use std::io;

use super::{malformed, put_list, put_str, put_type, Payload};
use crate::fir::{
    CapturedTypeParameter, ClassKind, ClassStatus, MemberHeader, MemberKind, MemberStatus,
    Modality, ModuleHeaders, ModuleStatuses, ParameterHeader, TypeParameterHeader, Variance,
    Visibility,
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
        is_override: match payload.byte()? {
            0 => false,
            1 => true,
            tag => return Err(malformed(format!("unknown override flag {tag}"))),
        },
    })
}
