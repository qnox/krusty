//! Exact property identity and declared ABI shared by dependency getter preparation and linking.

use super::body_lowering::LinkedAccessor;
use super::decline::KlibBodyDeclineReason;
use super::function_lowering::{
    raw_function_header, raw_function_header_with_class, HeaderPurpose,
};
use crate::libraries::{KlibAccessorRole, KlibBodyCallable};

pub(super) fn signature(
    selected: KlibBodyCallable<'_>,
) -> Option<crate::libraries::DependencyGetterSignature<'_>> {
    let accessor = selected.accessor()?;
    if accessor.role != KlibAccessorRole::Getter
        || selected.kind() != crate::libraries::ExternalCallableKind::Member
    {
        return None;
    }
    Some(crate::libraries::DependencyGetterSignature {
        owner: selected.class_contract()?.classifier,
        name: &accessor.name,
        parameters: selected.params(),
        result: selected.ret(),
        value_declaration: None,
    })
}

pub(super) fn authenticate(
    selected: KlibBodyCallable<'_>,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
) -> Result<Option<LinkedAccessor>, KlibBodyDeclineReason> {
    authenticate_role(selected, bodies, KlibAccessorRole::Getter)
}

/// The exact contract of a retained accessor export of either role: an earlier unit emitted the
/// accessor's body, which a call reads or writes through.
pub(super) fn authenticate_export(
    selected: KlibBodyCallable<'_>,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
) -> Result<Option<LinkedAccessor>, KlibBodyDeclineReason> {
    let Some(accessor) = selected.accessor() else {
        return Ok(None);
    };
    authenticate_role(selected, bodies, accessor.role)
}

fn authenticate_role(
    selected: KlibBodyCallable<'_>,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
    role: KlibAccessorRole,
) -> Result<Option<LinkedAccessor>, KlibBodyDeclineReason> {
    let Some(accessor) = selected.accessor() else {
        return Ok(None);
    };
    if !matches!(
        selected.signature(),
        crate::libraries::KlibDeclarationSignature::Accessor(_)
    ) {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "a getter contract belongs to a non-accessor declaration".to_owned(),
        ));
    }
    if accessor.role != role {
        return Ok(None);
    }
    if !matches!(
        selected.kind(),
        crate::libraries::ExternalCallableKind::Member
            | crate::libraries::ExternalCallableKind::Extension
            | crate::libraries::ExternalCallableKind::TopLevel
    ) {
        return Ok(None);
    }
    let identity = selected.identity();
    if bodies.declares_in_metadata(identity) {
        return metadata_accessor(selected, role).map(Some);
    }
    let (arena, function) = bodies.function(identity).ok_or_else(|| {
        KlibBodyDeclineReason::SignatureMismatch(
            "the selected accessor has no serialized function header".to_owned(),
        )
    })?;
    let class = if selected.is_member() {
        let class = super::class_headers::authenticate(selected, bodies)?;
        super::class_headers::authenticate_receiver(class.contract, class.arena, class.function)?;
        Some(class)
    } else {
        None
    };
    let header = if let Some(class) = class.as_ref() {
        raw_function_header_with_class(
            Some(selected),
            HeaderPurpose::External,
            class.arena,
            class.function,
            class.types.clone(),
        )?
    } else {
        raw_function_header(Some(selected), HeaderPurpose::External, arena, function)?
    };
    let (params, ret, context_count, extension, receiver) = header.linked_signature();
    // A top-level extension is selected as one; a generic signature records the receiver of
    // any other extension, a member extension among them.
    let selected_extension = selected.kind() == crate::libraries::ExternalCallableKind::Extension
        || selected
            .generic_signature()
            .is_some_and(|signature| signature.receiver.is_some());
    if extension != selected_extension {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "the accessor receiver role differs from its selected declaration".to_owned(),
        ));
    }
    let (declared_receiver, class_type_parameters) = match class {
        Some(class) => {
            let declared = super::class_headers::declared_receiver(class.contract);
            if receiver != Some(declared) {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "the accessor receiver differs from its declaring class application".to_owned(),
                ));
            }
            (Some(declared), class.formals)
        }
        None => {
            if receiver.is_some() {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a top-level accessor has a dispatch receiver".to_owned(),
                ));
            }
            (None, Vec::new())
        }
    };
    let generic = selected.generic_signature();
    let type_parameters = selected
        .type_parameters()
        .iter()
        .map(|parameter| match parameter.kind() {
            crate::types::TyKind::TyParam(name, _) => Some(name),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "an accessor formal is not a type parameter".to_owned(),
            )
        })?;
    let type_parameter_bounds = generic
        .map(|signature| signature.formal_bounds.clone())
        .unwrap_or_default();
    let reified_type_parameters = selected.reified_type_parameter_ordinals().to_vec();
    if type_parameter_bounds.len() != type_parameters.len() {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "an accessor's generic bounds do not match its formal list".to_owned(),
        ));
    }
    Ok(Some(LinkedAccessor {
        property: accessor.property,
        write: role == KlibAccessorRole::Setter,
        receiver: declared_receiver,
        params: params.to_vec(),
        ret,
        context_count,
        extension_receiver: extension,
        class_type_parameters,
        callable: None,
        type_parameters,
        type_parameter_bounds,
        reified_type_parameters,
    }))
}

/// The accessor of a non-generic class a library declares in its metadata alone, as an interop
/// struct member: no IR is serialized for it, so the provider's selected declaration is the whole
/// contract. The class is the receiver; the accessor takes no context, extension or type
/// parameter of its own. A top-level one is the getter of an interop C global, which reads with
/// no receiver and no parameter; the provider declares only such getters in metadata alone.
fn metadata_accessor(
    selected: KlibBodyCallable<'_>,
    role: KlibAccessorRole,
) -> Result<LinkedAccessor, KlibBodyDeclineReason> {
    let mismatch = |detail: &str| KlibBodyDeclineReason::SignatureMismatch(detail.to_owned());
    let accessor = selected
        .accessor()
        .ok_or_else(|| mismatch("a metadata accessor has no property identity"))?;
    if selected.kind() == crate::libraries::ExternalCallableKind::TopLevel {
        if role != KlibAccessorRole::Getter
            || !selected.params().is_empty()
            || selected.context_count() != 0
            || !selected.type_parameters().is_empty()
            || selected
                .generic_signature()
                .is_some_and(|generic| generic.receiver.is_some())
        {
            return Err(mismatch(
                "a top-level metadata accessor is not a plain getter of no parameters",
            ));
        }
        return Ok(LinkedAccessor {
            property: accessor.property,
            write: false,
            receiver: None,
            params: Vec::new(),
            ret: selected.ret(),
            context_count: 0,
            extension_receiver: false,
            class_type_parameters: Vec::new(),
            callable: None,
            type_parameters: Vec::new(),
            type_parameter_bounds: Vec::new(),
            reified_type_parameters: Vec::new(),
        });
    }
    let class = selected
        .class_contract()
        .filter(|_| selected.is_member())
        .ok_or_else(|| mismatch("a metadata accessor is not a class member"))?;
    if !class.parameters.formals.is_empty()
        || selected.context_count() != 0
        || !selected.type_parameters().is_empty()
        || selected
            .generic_signature()
            .is_some_and(|generic| generic.receiver.is_some())
    {
        return Err(mismatch(
            "a metadata accessor is not a plain member of a non-generic class",
        ));
    }
    Ok(LinkedAccessor {
        property: accessor.property,
        write: role == KlibAccessorRole::Setter,
        receiver: Some(super::class_headers::declared_receiver(class)),
        params: selected.params().to_vec(),
        ret: selected.ret(),
        context_count: 0,
        extension_receiver: false,
        class_type_parameters: Vec::new(),
        callable: None,
        type_parameters: Vec::new(),
        type_parameter_bounds: Vec::new(),
        reified_type_parameters: Vec::new(),
    })
}
