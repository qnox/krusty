//! The actual instance/constructor parameter frame of a serialized class initializer.

use super::super::class_headers::ClassMemberHeader;
use super::*;

pub(in super::super) fn initializer_header(
    header: &ClassMemberHeader<'_, '_>,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    let receiver = header
        .class
        .this_receiver
        .as_ref()
        .ok_or_else(|| mismatch("a class initializer has no instance receiver".to_owned()))?;
    let mut values = HashMap::default();
    values.insert(
        receiver.base.symbol.clone(),
        ParameterValue {
            index: 0,
            stable_read: true,
            erased: None,
        },
    );
    let mut params = Vec::new();
    let mut identities = Vec::new();
    let mut defaults = Vec::new();
    // An inner class's initializer takes the outer instance its constructor receives first, so
    // that it numbers every value as the constructor does.
    if let Some(outer) = header.outer {
        let receiver = header.function.dispatch_receiver.as_ref().ok_or_else(|| {
            mismatch("an inner class constructor has no outer instance".to_owned())
        })?;
        values.insert(
            receiver.base.symbol.clone(),
            ParameterValue {
                index: 1,
                stable_read: true,
                erased: None,
            },
        );
        params.push(outer.ty);
        identities.push(IrParameterIdentity::generated(
            crate::ir::IrGeneratedParameterRole::OuterInstance,
            None,
        ));
        defaults.push(None);
    }
    let prefix = params.len();
    for (ordinal, parameter) in header.function.regular_parameters.iter().enumerate() {
        let index = u32::try_from(ordinal + 1 + prefix).expect("constructor parameters fit u32");
        if values
            .insert(
                parameter.base.symbol.clone(),
                ParameterValue {
                    index,
                    stable_read: true,
                    erased: None,
                },
            )
            .is_some()
        {
            return Err(mismatch(
                "a constructor parameter repeats the instance receiver or another parameter"
                    .to_owned(),
            ));
        }
        params.push(semantic_type(header.arena, &header.types, parameter.ty)?);
        identities.push(IrParameterIdentity::source(parameter.name.clone()));
        defaults.push(parameter.default_value);
    }
    Ok(FunctionHeader {
        name: header.function.name.clone(),
        params,
        ret: Ty::Unit,
        identities,
        context_count: 0,
        extension_receiver: false,
        suspend: false,
        dispatch_receiver: None,
        dispatch_receiver_symbol: None,
        receiver_slot: Some(header.contract.classifier),
        value_receiver: None,
        singleton_extension_unread_receiver: None,
        values,
        // Each parameter's default, lowered in this frame for the constructor's default-argument
        // entry, whose frame lays out the instance and the parameters as this one does.
        defaults,
        type_parameters: header.types.clone(),
        erasures: HashMap::default(),
        erased_result: None,
    })
}

/// The frame of a constructor template: a function of the constructor's value parameters that
/// returns the constructed instance. The instance is a local the body declares, not a parameter:
/// the template builds it from the constructor's delegation and runs the constructor's own
/// statements on it.
pub(in super::super) fn constructor_template_header(
    header: &ClassMemberHeader<'_, '_>,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    if header.outer.is_some() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "an inner class constructor template",
        ));
    }
    let mut values = HashMap::default();
    let mut params = Vec::new();
    let mut identities = Vec::new();
    let mut defaults = Vec::new();
    for (ordinal, parameter) in header.function.regular_parameters.iter().enumerate() {
        let index = u32::try_from(ordinal).expect("constructor parameters fit u32");
        bind_slot(&mut values, &parameter.base.symbol, index)?;
        params.push(semantic_type(header.arena, &header.types, parameter.ty)?);
        identities.push(IrParameterIdentity::source(parameter.name.clone()));
        defaults.push(parameter.default_value);
    }
    Ok(FunctionHeader {
        name: header.function.name.clone(),
        params,
        ret: super::super::class_headers::declared_receiver(header.contract),
        identities,
        context_count: 0,
        extension_receiver: false,
        suspend: false,
        dispatch_receiver: None,
        dispatch_receiver_symbol: None,
        receiver_slot: None,
        value_receiver: None,
        singleton_extension_unread_receiver: None,
        values,
        defaults,
        type_parameters: header.types.clone(),
        erasures: HashMap::default(),
        erased_result: None,
    })
}

/// The instance a same-library file-local class initializer runs on: its receiver parameter, the
/// receiver's declared type, and the outer instance type an inner class's constructor takes first.
pub(in super::super) struct LocalInitializerInstance<'a> {
    pub(in super::super) receiver: &'a KlibIrParameter,
    pub(in super::super) receiver_ty: Ty,
    pub(in super::super) outer: Option<Ty>,
}

/// The initializer frame of a same-library file-local class. Slot 0 is the instance receiver at
/// its declared type, including the class's type arguments; the constructor parameters follow.
pub(in super::super) fn local_initializer_header(
    function: &KlibIrFunction,
    with_parameters: bool,
    instance: LocalInitializerInstance<'_>,
    arena: &KlibIrArena,
    types: &KlibTypeParameters,
    resolve: &dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    let LocalInitializerInstance {
        receiver,
        receiver_ty,
        outer,
    } = instance;
    let mut values = HashMap::default();
    bind_slot(&mut values, &receiver.base.symbol, 0)?;
    let mut params = Vec::new();
    let mut identities = Vec::new();
    let mut defaults = Vec::new();
    // An inner class's initializer takes the outer instance its constructor receives first, so
    // that it numbers every value as the constructor does: the superclass constructor's arguments
    // it lowers are evaluated in the constructor's frame.
    if let Some(outer) = outer {
        let receiver = function.dispatch_receiver.as_ref().ok_or_else(|| {
            mismatch("an inner class constructor has no outer instance".to_owned())
        })?;
        bind_slot(&mut values, &receiver.base.symbol, 1)?;
        params.push(outer);
        identities.push(IrParameterIdentity::generated(
            crate::ir::IrGeneratedParameterRole::OuterInstance,
            None,
        ));
        defaults.push(None);
    }
    let prefix = params.len();
    let parameters = if with_parameters {
        function.regular_parameters.as_slice()
    } else {
        &[]
    };
    for (ordinal, parameter) in parameters.iter().enumerate() {
        let index = u32::try_from(ordinal + 1 + prefix).expect("constructor parameters fit u32");
        bind_slot(&mut values, &parameter.base.symbol, index)?;
        params.push(semantic_type_in(arena, types, parameter.ty, resolve)?);
        identities.push(IrParameterIdentity::source(parameter.name.clone()));
        defaults.push(parameter.default_value);
    }
    Ok(member_header(
        BoundParameters {
            name: function.name.clone(),
            params,
            ret: Ty::Unit,
            identities,
            defaults,
            values,
        },
        receiver_ty,
        types.clone(),
    ))
}

/// A member function of a same-library file-local class. Its dispatch receiver is the class.
pub(in super::super) fn local_member_header(
    function: &KlibIrFunction,
    arena: &KlibIrArena,
    types: &KlibTypeParameters,
    receiver_ty: Ty,
    resolve: &dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    if function.constructor {
        return Err(mismatch(
            "a constructor is not a member function of its class".to_owned(),
        ));
    }
    // A member's own type parameters are formals of its frame beside its class's.
    let types = &declared_type_parameters::own(function, arena, types.clone(), resolve)?;
    if !function.context_parameters.is_empty() || function.companion_extension_class.is_some() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a member context of a non-public class",
        ));
    }
    let Some(receiver) = &function.dispatch_receiver else {
        return Err(mismatch(
            "a member of a non-public class has no instance receiver".to_owned(),
        ));
    };
    if semantic_type_in(arena, types, receiver.ty, resolve)? != receiver_ty {
        return Err(mismatch(
            "a member receiver is not its declaring class".to_owned(),
        ));
    }
    let mut values = HashMap::default();
    bind_slot(&mut values, &receiver.base.symbol, 0)?;
    let mut params = Vec::new();
    let mut identities = Vec::new();
    let mut defaults = Vec::new();
    // A member extension takes its extension receiver as its first parameter, after the
    // dispatch receiver's slot.
    if let Some(extension) = &function.extension_receiver {
        bind_slot(&mut values, &extension.base.symbol, 1)?;
        params.push(semantic_type_in(arena, types, extension.ty, resolve)?);
        identities.push(IrParameterIdentity::extension_receiver());
        defaults.push(None);
    }
    let prefix = params.len();
    for (ordinal, parameter) in function.regular_parameters.iter().enumerate() {
        let index = u32::try_from(ordinal + 1 + prefix).expect("member parameters fit u32");
        bind_slot(&mut values, &parameter.base.symbol, index)?;
        params.push(semantic_type_in(arena, types, parameter.ty, resolve)?);
        identities.push(IrParameterIdentity::source(parameter.name.clone()));
        defaults.push(parameter.default_value);
    }
    let mut header = member_header(
        BoundParameters {
            name: function.name.clone(),
            params,
            ret: semantic_type_in(arena, types, function.return_type, resolve)?,
            identities,
            defaults,
            values,
        },
        receiver_ty,
        types.clone(),
    );
    header.extension_receiver = function.extension_receiver.is_some();
    header.suspend = function.base.flags & crate::metadata::function_flags::IS_SUSPEND != 0;
    Ok(header)
}

fn bind_slot(
    values: &mut HashMap<KlibIrSymbol, ParameterValue>,
    symbol: &KlibIrSymbol,
    index: u32,
) -> Result<(), KlibBodyDeclineReason> {
    if values
        .insert(
            symbol.clone(),
            ParameterValue {
                index,
                stable_read: true,
                erased: None,
            },
        )
        .is_some()
    {
        return Err(mismatch(
            "a parameter repeats the instance receiver or another parameter".to_owned(),
        ));
    }
    Ok(())
}

struct BoundParameters {
    name: String,
    params: Vec<Ty>,
    ret: Ty,
    identities: Vec<IrParameterIdentity>,
    defaults: Vec<Option<KlibIrExprId>>,
    values: HashMap<KlibIrSymbol, ParameterValue>,
}

fn member_header(
    bound: BoundParameters,
    receiver_ty: Ty,
    type_parameters: KlibTypeParameters,
) -> FunctionHeader {
    FunctionHeader {
        name: bound.name,
        params: bound.params,
        ret: bound.ret,
        identities: bound.identities,
        context_count: 0,
        extension_receiver: false,
        suspend: false,
        dispatch_receiver: Some(receiver_ty),
        dispatch_receiver_symbol: None,
        receiver_slot: None,
        value_receiver: Some(receiver_ty),
        singleton_extension_unread_receiver: None,
        values: bound.values,
        defaults: bound.defaults,
        type_parameters,
        erasures: HashMap::default(),
        erased_result: None,
    }
}
