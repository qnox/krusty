//! Properties with a backing field and default accessors, as Kotlin's IR serializer writes them:
//! the member properties of a class the writer writes, and a file's top-level properties.
//!
//! Each is an `IrProperty` holding its backing `IrField`, with the field's initializer, and the
//! compiler's default getter, and setter for a `var`, which read and write that field. A member
//! property's accessors receive the instance and its field is an instance field. A top-level
//! property's accessors receive nothing and its field is static.

use super::body_encoding::BodyEncoder;
use super::body_tree::{
    expression_body, supported_type, BodyExprId, BodyKind, BodyScope, BodyStatement, CallTarget,
    FunctionBody, ModuleFunctions, ValueRef,
};
use super::inline_ir::{
    BodyFacts, Component, DeclarationSignatures, FileWriter, PreparedFunction, PreparedParameter,
};
use super::ir_tables::{lattice, symbol, FIELD_SYMBOL, PROPERTY_SYMBOL};
use crate::ir::{IrFile, IrLocalPropertyLayout, IrPackageProperty, IrStatic, IrStaticAccessor};
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
use crate::metadata::protobuf::Pb;
use crate::types::{Ty, Visibility};

/// The `isStatic` bit of a field's flag word, after its visibility (1..3), `isFinal` (4) and
/// `isExternal` (5).
const STATIC_FIELD: u64 = 1 << 6;

pub(super) struct PreparedProperty {
    signature: KlibPublicIdSignature,
    name: String,
    flags: u64,
    ty: Ty,
    /// `None` for a property that stores nothing: a computed one, or one a subclass implements.
    field: Option<PreparedField>,
    getter: PreparedFunction,
    setter: Option<PreparedFunction>,
    source_order: u32,
    /// The applications of annotations the property's own declaration states.
    pub(super) annotations: Vec<super::annotation_ir::PreparedAnnotation>,
}

impl PreparedProperty {
    /// The applications written on the getter and on the setter, when it has one.
    pub(super) fn set_field_annotations(
        &mut self,
        annotations: Vec<super::annotation_ir::PreparedAnnotation>,
    ) {
        if let Some(field) = &mut self.field {
            field.annotations = annotations;
        }
    }

    pub(super) fn set_accessor_annotations(
        &mut self,
        annotations: super::annotation_ir::PreparedAccessorAnnotations,
    ) {
        self.getter.annotations = annotations.getter;
        if let Some(own) = &mut self.setter {
            own.annotations = annotations.setter;
            if let Some(value) = own.parameters.last_mut() {
                value.annotations = annotations.setter_parameter;
            }
        }
    }
}

struct PreparedField {
    flags: u64,
    /// The type of a delegated property's `$delegate` field, which holds the delegate; `None` for
    /// a backing field, which has the property's type.
    delegate: Option<Ty>,
    /// The applications of annotations the field's declaration states.
    annotations: Vec<super::annotation_ir::PreparedAnnotation>,
    initializer: FieldInitializer,
}

pub(super) enum FieldInitializer {
    /// The primary-constructor parameter a constructor-declared property is initialized from.
    Parameter(usize),
    /// An initializer expression. A member property's is evaluated with `this` and the primary
    /// constructor's parameters in scope, a top-level property's with nothing in scope.
    Expression(FunctionBody, BodyExprId),
}

/// The declaration a property's default accessors are generated for.
pub(super) struct DefaultAccessors<'a> {
    pub(super) file_name: &'a str,
    /// The class whose instance the accessors receive, or `None` for a top-level property.
    pub(super) owner: Option<Ty>,
    pub(super) name: &'a str,
    pub(super) ty: Ty,
    pub(super) visibility: Visibility,
    /// Kotlin IR's modality value: 0 for `final`, 1 for `open`.
    pub(super) modality: u64,
    pub(super) getter: KlibAccessorIdSignature,
    /// The setter's identity, for a `var`.
    pub(super) setter: Option<KlibAccessorIdSignature>,
    pub(super) overridden_getters: Vec<CallTarget>,
    pub(super) overridden_setters: Vec<CallTarget>,
}

/// The property `accessors` describes, stored in a backing field `initializer` initializes.
pub(super) fn default_property(
    accessors: DefaultAccessors<'_>,
    initializer: FieldInitializer,
    source_order: u32,
) -> PreparedProperty {
    let DefaultAccessors {
        file_name,
        owner,
        name,
        ty,
        visibility,
        modality,
        getter: getter_signature,
        setter: setter_signature,
        overridden_getters,
        overridden_setters,
    } = accessors;
    let signature = getter_signature.property().clone();
    let visibility =
        crate::metadata::declaration_flags::declaration_visibility_bits(visibility) << 1;
    let accessor_flags = visibility | (modality << 4);
    // A member accessor's first parameter slot is the instance it receives.
    let receiver = |body: &mut FunctionBody| {
        owner.map(|owner| body.push(owner, BodyKind::GetValue(ValueRef::Parameter(0))))
    };
    let value_slot = u32::from(owner.is_some());
    let accessor_function = |signature: KlibAccessorIdSignature,
                             name: String,
                             parameters: Vec<PreparedParameter>,
                             result: Ty,
                             overridden: Vec<CallTarget>,
                             body: FunctionBody| PreparedFunction {
        signature: CallTarget::Accessor(signature),
        name,
        origin: "DEFAULT_PROPERTY_ACCESSOR",
        file_name: file_name.to_owned(),
        flags: accessor_flags,
        inline_only: false,
        prepared: None,
        dispatch_receiver: owner,
        parameters,
        context_count: 0,
        extension_parameter: None,
        result,
        type_parameters: Vec::new(),
        overridden,
        source_order: None,
        annotations: Vec::new(),
        body: Some(body),
    };
    let mut getter_body = FunctionBody::default();
    let this = receiver(&mut getter_body);
    let read = getter_body.push(
        ty,
        BodyKind::GetField {
            property: signature.clone(),
            receiver: this,
        },
    );
    let returned = getter_body.push(Ty::Nothing, BodyKind::Return(read));
    getter_body
        .statements
        .push(BodyStatement::Expression(returned));
    let getter = accessor_function(
        getter_signature,
        format!("<get-{name}>"),
        Vec::new(),
        ty,
        overridden_getters,
        getter_body,
    );
    let is_var = setter_signature.is_some();
    let setter = setter_signature.map(|setter_signature| {
        let mut body = FunctionBody::default();
        let this = receiver(&mut body);
        let value = body.push(ty, BodyKind::GetValue(ValueRef::Parameter(value_slot)));
        let write = body.push(
            Ty::Unit,
            BodyKind::SetField {
                property: signature.clone(),
                receiver: this,
                value,
            },
        );
        body.statements.push(BodyStatement::Expression(write));
        accessor_function(
            setter_signature,
            format!("<set-{name}>"),
            vec![PreparedParameter {
                origin: "DEFINED",
                name: "<set-?>".to_owned(),
                ty,
                default: None,
                vararg_element: None,
                inline_modifier: crate::types::InlineParameterModifier::None,
                assignable: false,
                annotations: Vec::new(),
            }],
            Ty::Unit,
            overridden_setters,
            body,
        )
    });
    let is_var = u64::from(is_var);
    // A backing field is private, and final unless its property is a `var`; a top-level
    // property's is static.
    let static_field = if owner.is_none() { STATIC_FIELD } else { 0 };
    PreparedProperty {
        signature,
        name: name.to_owned(),
        // `isVar` (bit 8), `hasGetter` (bit 9) and `hasSetter` (bit 10).
        flags: visibility | (modality << 4) | (is_var << 8) | (1 << 9) | (is_var << 10),
        ty,
        field: Some(PreparedField {
            flags: (1 << 1) | ((1 - is_var) << 4) | static_field,
            delegate: None,
            annotations: Vec::new(),
            initializer,
        }),
        getter,
        setter,
        source_order,
        annotations: Vec::new(),
    }
}

/// A member `val` delegated to the value `initializer` computes, of type `delegate`, and read
/// through `getter`, which asks the delegate for the value.
pub(super) struct DelegatedProperty<'a> {
    pub(super) signature: KlibPublicIdSignature,
    pub(super) name: &'a str,
    pub(super) visibility: Visibility,
    /// Kotlin IR's modality value: 0 for `final`, 1 for `open`.
    pub(super) modality: u64,
    pub(super) ty: Ty,
    pub(super) delegate: Ty,
    pub(super) initializer: FieldInitializer,
    pub(super) getter: PreparedFunction,
    pub(super) source_order: u32,
}

pub(super) fn delegated_property(declaration: DelegatedProperty<'_>) -> PreparedProperty {
    let DelegatedProperty {
        signature,
        name,
        visibility,
        modality,
        ty,
        delegate,
        initializer,
        getter,
        source_order,
    } = declaration;
    let visibility =
        crate::metadata::declaration_flags::declaration_visibility_bits(visibility) << 1;
    PreparedProperty {
        signature,
        name: name.to_owned(),
        // `hasGetter` (bit 9) and `isDelegated` (bit 15).
        flags: visibility | (modality << 4) | (1 << 9) | (1 << 15),
        ty,
        // The `$delegate` field is private and final.
        field: Some(PreparedField {
            flags: (1 << 1) | (1 << 4),
            delegate: Some(delegate),
            annotations: Vec::new(),
            initializer,
        }),
        getter,
        setter: None,
        source_order,
        annotations: Vec::new(),
    }
}

/// A member `val` that stores nothing, read through `getter`: one computed by a getter body, or
/// one a subclass implements, whose getter has no body. `modality` is Kotlin IR's: 0 for `final`,
/// 1 for `open`, 2 for `abstract`.
pub(super) fn getter_only_property(
    signature: KlibPublicIdSignature,
    name: &str,
    visibility: Visibility,
    modality: u64,
    ty: Ty,
    getter: PreparedFunction,
    source_order: u32,
) -> PreparedProperty {
    let visibility =
        crate::metadata::declaration_flags::declaration_visibility_bits(visibility) << 1;
    PreparedProperty {
        signature,
        name: name.to_owned(),
        // `hasGetter` (bit 9).
        flags: visibility | (modality << 4) | (1 << 9),
        ty,
        field: None,
        getter,
        setter: None,
        source_order,
        annotations: Vec::new(),
    }
}

impl PreparedProperty {
    /// The identity of the property, which its backing field's reads name.
    pub(super) fn signature(&self) -> &KlibPublicIdSignature {
        &self.signature
    }

    /// The property's name.
    pub(super) fn name(&self) -> &str {
        &self.name
    }

    /// The property's type.
    pub(super) fn ty(&self) -> Ty {
        self.ty
    }

    /// The property's place among its file's or its class's declarations.
    pub(super) fn source_order(&self) -> u32 {
        self.source_order
    }

    /// Whether the property's initializer and accessors link to the module's other files.
    pub(super) fn links(&self, module: &ModuleFunctions) -> bool {
        let initializer = match self.field.as_ref().map(|field| &field.initializer) {
            Some(FieldInitializer::Expression(body, _)) => body.links(module),
            Some(FieldInitializer::Parameter(_)) | None => true,
        };
        initializer
            && super::annotation_ir::all_link(&self.annotations, module)
            && self
                .field
                .as_ref()
                .is_none_or(|field| super::annotation_ir::all_link(&field.annotations, module))
            && self.getter.links(module)
            && self
                .setter
                .as_ref()
                .is_none_or(|setter| setter.links(module))
    }

    /// Whether the primary constructor's parameter at this index initializes the backing field.
    pub(super) fn initializing_parameter(&self) -> Option<usize> {
        match self.field.as_ref()?.initializer {
            FieldInitializer::Parameter(parameter) => Some(parameter),
            FieldInitializer::Expression(..) => None,
        }
    }
}

/// The top-level properties of `ir`, or `None` when one is a property this writer does not write
/// yet: only a public or internal `val` or `var` stored in a backing field its initializer
/// initializes, read and written through the default accessors, is written.
pub(super) fn package_properties(
    ir: &IrFile,
    file_name: &str,
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
) -> Option<Vec<PreparedProperty>> {
    let scope = BodyScope {
        ir,
        declarations,
        callables: facts.callables,
        builtins: facts.builtins,
        exports: facts.exports,
        inline_file: facts.inline_file,
        dependency_inline_bodies: facts.dependency_inline_bodies,
        parameters: &[],
        type_parameters: &[],
    };
    ir.package_properties
        .iter()
        .map(|property| package_property(ir, file_name, property, &scope, facts))
        .collect()
}

/// The name of the first top-level property of `ir` this writer declines, for the diagnostic that
/// names what a library cannot be written for. `None` when each is written.
pub(super) fn declined_package_property(
    ir: &IrFile,
    file_name: &str,
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
) -> Option<String> {
    let scope = BodyScope {
        ir,
        declarations,
        callables: facts.callables,
        builtins: facts.builtins,
        exports: facts.exports,
        inline_file: facts.inline_file,
        dependency_inline_bodies: facts.dependency_inline_bodies,
        parameters: &[],
        type_parameters: &[],
    };
    ir.package_properties
        .iter()
        .find(|property| package_property(ir, file_name, property, &scope, facts).is_none())
        .map(|property| property.name.clone())
}

/// A top-level property's storage when its declaration and accessors are supported by this writer.
pub(super) fn package_property_storage<'a>(
    ir: &'a IrFile,
    property: &IrPackageProperty,
) -> Option<&'a IrStatic> {
    let modifiers = &property.modifiers;
    if modifiers.declared_getter
        || modifiers.declared_setter
        || modifiers.delegated
        || modifiers.lateinit
        || modifiers.getter_inline
        || modifiers.setter_inline
        || property.receiver.is_some()
        || !property.type_params.is_empty()
        || !property.context_parameters.is_empty()
        || property.is_const
        || !property.has_backing_field
        || !matches!(
            property.visibility,
            Visibility::Public | Visibility::Internal
        )
        || property.setter_visibility != property.visibility
        || !supported_type(property.ty, &[])
    {
        return None;
    }
    let IrLocalPropertyLayout::TopLevelStorage {
        storage,
        getter: None,
        setter: None,
        qualifier: None,
    } = ir.local_property_layouts.get(&property.property)?
    else {
        return None;
    };
    let storage = ir.statics.get(*storage as usize)?;
    if storage.owner.is_some()
        || storage.property_delegate
        || storage.is_lateinit
        || storage.accessors.getter != IrStaticAccessor::Default
        || (property.mutable && storage.accessors.setter != IrStaticAccessor::Default)
    {
        return None;
    }
    Some(storage)
}

fn package_property(
    ir: &IrFile,
    file_name: &str,
    property: &IrPackageProperty,
    scope: &BodyScope<'_>,
    facts: &BodyFacts<'_>,
) -> Option<PreparedProperty> {
    let storage = package_property_storage(ir, property)?;
    let (body, expression) = expression_body(scope, storage.init?)?;
    let accessor = |setter: bool| -> Option<KlibAccessorIdSignature> {
        let operation = if setter {
            crate::backend::ExportedPropertyAccessor::Setter(property.property)
        } else {
            crate::backend::ExportedPropertyAccessor::Getter(property.property)
        };
        let (_, identity) = facts
            .exports
            .property_accessors()
            .iter()
            .find(|(exported, _)| *exported == operation)?;
        match &identity.declaration {
            KlibDeclarationSignature::Accessor(signature) => Some(signature.clone()),
            _ => None,
        }
    };
    let setter = if property.mutable {
        Some(accessor(true)?)
    } else {
        None
    };
    let field_site = ir
        .package_property_annotations
        .get(&property.property)
        .map(|annotations| &annotations.field);
    let accessor_sites = ir.accessor_annotations.get(&property.property);
    let annotations = super::annotation_ir::prepare_property(
        &property.annotations,
        ir.package_property_annotations
            .get(&property.property)
            .map(|annotations| &annotations.property),
        &[],
        field_site.map_or(0, |site| site.declared_applications().len())
            + accessor_sites.map_or(0, |sites| {
                sites.getter.declared_applications().len()
                    + sites.setter.declared_applications().len()
                    + sites.setter_parameter.declared_applications().len()
            }),
        facts,
    )?;
    let field_annotations = super::annotation_ir::prepare_field(field_site, facts)?;
    let accessor_annotations = super::annotation_ir::prepare_accessors(
        ir.accessor_annotations.get(&property.property),
        property.mutable,
        facts,
    )?;
    let mut prepared = default_property(
        DefaultAccessors {
            file_name,
            owner: None,
            name: &property.name,
            ty: property.ty,
            visibility: property.visibility,
            modality: 0,
            getter: accessor(false)?,
            setter,
            overridden_getters: Vec::new(),
            overridden_setters: Vec::new(),
        },
        FieldInitializer::Expression(body, expression),
        property.source_order,
    );
    prepared.annotations = annotations;
    prepared.set_field_annotations(field_annotations);
    prepared.set_accessor_annotations(accessor_annotations);
    Some(prepared)
}

/// The values a member property's field initializer reads: the class's `this` receiver, and
/// the primary constructor's parameters with their types.
pub(super) struct ClassInitializerScope<'a> {
    pub(super) this_symbol: u64,
    pub(super) primary_parameters: &'a [(u64, Ty)],
}

impl ClassInitializerScope<'_> {
    /// The value slots of a property initializer or an `init` block: the class's `this`
    /// receiver, then the primary constructor's parameters.
    pub(super) fn slots(&self) -> Vec<u64> {
        std::iter::once(self.this_symbol)
            .chain(self.primary_parameters.iter().map(|(symbol, _)| *symbol))
            .collect()
    }
}

/// The property's `IrDeclaration` message. `class` is the scope of a member property's
/// initializer, and `None` for a top-level property.
pub(super) fn write_property(
    writer: &mut FileWriter,
    property: &PreparedProperty,
    class: Option<&ClassInitializerScope<'_>>,
) -> Vec<u8> {
    let tables = &mut writer.tables;
    let signature = tables.public_signature(&property.signature);
    let mut base = Pb::new();
    base.field_varint(1, symbol(signature, PROPERTY_SYMBOL));
    base.field_varint(2, u64::from(tables.string("DEFINED")));
    base.field_varint(4, property.flags);
    for annotation in &property.annotations {
        let encoded =
            BodyEncoder::new(tables, 0, &[], &[]).annotation(&annotation.body, annotation.call);
        base.repeated_message(5, &encoded);
    }
    let name = tables.string(&property.name);
    let mut encoded = Pb::new();
    encoded.field_message(1, &base);
    encoded.field_varint(2, u64::from(name));

    if let Some(stored) = &property.field {
        let field_signature = tables.field_signature(&property.signature);
        let field_symbol = symbol(field_signature, FIELD_SYMBOL);
        let mut field_base = Pb::new();
        field_base.field_varint(1, field_symbol);
        let origin = if stored.delegate.is_some() {
            "PROPERTY_DELEGATE"
        } else {
            "PROPERTY_BACKING_FIELD"
        };
        field_base.field_varint(2, u64::from(tables.string(origin)));
        field_base.field_varint(4, stored.flags);
        for annotation in &stored.annotations {
            let encoded =
                BodyEncoder::new(tables, 0, &[], &[]).annotation(&annotation.body, annotation.call);
            field_base.repeated_message(5, &encoded);
        }
        let ty = tables.ty(stored.delegate.unwrap_or(property.ty), &[]);
        let name = match stored.delegate {
            Some(_) => tables.string(&format!("{}$delegate", property.name)),
            None => name,
        };
        let initializer = match (&stored.initializer, class) {
            (FieldInitializer::Parameter(parameter), Some(class)) => {
                let (parameter_symbol, parameter_ty) = class.primary_parameters[*parameter];
                // The field's initializer reads the primary-constructor parameter that declares it.
                let mut read = Pb::new();
                read.field_varint(1, parameter_symbol);
                read.field_varint(
                    2,
                    u64::from(tables.string("INITIALIZE_PROPERTY_FROM_PARAMETER")),
                );
                let mut initializer = Pb::new();
                initializer.field_varint(2, u64::from(tables.ty(parameter_ty, &[])));
                initializer.field_message(6, &read);
                tables.body(initializer.canonical().into_bytes())
            }
            (FieldInitializer::Parameter(_), None) => {
                unreachable!("only a member property is initialized from a constructor parameter")
            }
            (FieldInitializer::Expression(body, expression), Some(class)) => {
                BodyEncoder::new(tables, class.this_symbol, &class.slots(), &[])
                    .expression_body(body, *expression)
            }
            (FieldInitializer::Expression(body, expression), None) => {
                BodyEncoder::new(tables, field_symbol, &[], &[]).expression_body(body, *expression)
            }
        };
        let mut field = Pb::new();
        field.field_message(1, &field_base);
        field.field_varint(2, lattice(name, ty));
        field.field_varint(3, u64::from(initializer));
        encoded.field_message(3, &field);
    }
    let getter = writer.function_message(&property.getter, Component::Main);
    encoded.field_message(4, &getter);
    if let Some(setter) = &property.setter {
        let setter = writer.function_message(setter, Component::Main);
        encoded.field_message(5, &setter);
    }
    let mut declaration = Pb::new();
    declaration.field_message(7, &encoded);
    declaration.canonical().into_bytes()
}

/// A top-level property's `IrDeclaration`, keyed by its signature's table index.
pub(super) fn write_package_property(
    writer: &mut FileWriter,
    property: &PreparedProperty,
) -> (u32, Vec<u8>) {
    let signature = writer.tables.public_signature(&property.signature);
    (signature, write_property(writer, property, None))
}
