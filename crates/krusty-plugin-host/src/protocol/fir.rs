//! How [`ClassHeader`]s are framed to the host and the [`ClassStatus`]es it answers with, read in
//! `adapter/FirHeaders.kt`.

use std::io;

use super::{malformed, put_list, put_str, Payload};
use crate::fir::{ClassHeader, ClassKind, ClassStatus, Modality};
use krusty_plugin_api::ir::ClassName;

pub(super) fn put_headers(payload: &mut Vec<u8>, headers: &[ClassHeader]) {
    put_list(payload, headers, |payload, header| {
        put_class(payload, &header.name);
        payload.push(match header.kind {
            ClassKind::Class => 0,
            ClassKind::Interface => 1,
            ClassKind::Object => 2,
            ClassKind::Enum => 3,
            ClassKind::Annotation => 4,
        });
        put_modality(payload, header.modality);
        put_list(payload, &header.annotations, put_class);
        put_list(payload, &header.supertypes, put_class);
        put_list(payload, &header.functions, |payload, function| {
            put_str(payload, &function.name);
            put_modality(payload, function.modality);
        });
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

pub(super) fn read_statuses(payload: &mut Payload) -> io::Result<Vec<ClassStatus>> {
    payload.list(|payload| {
        Ok(ClassStatus {
            modality: read_modality(payload)?,
            functions: payload.list(read_modality)?,
        })
    })
}
