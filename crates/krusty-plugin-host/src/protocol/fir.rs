//! How [`ClassHeader`]s are framed to the host and the [`ClassStatus`]es it answers with, read in
//! `adapter/FirHeaders.kt`.

use std::io;

use super::{malformed, put_list, put_str, Payload};
use crate::fir::{
    ClassKind, ClassStatus, MemberHeader, MemberKind, MemberStatus, Modality, ModuleHeaders,
    ModuleStatuses, Visibility,
};
use krusty_plugin_api::ir::ClassName;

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
        put_list(payload, &header.supertypes, put_class);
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
