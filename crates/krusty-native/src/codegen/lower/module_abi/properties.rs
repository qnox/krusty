//! A property declared in one file of the module and read or written from another.
//!
//! The plan is keyed by the checked [`PropertyId`]. Its ABI is two hidden entry points named from
//! that identity: a getter, and a setter for a `var`. A member takes its receiver first, carried
//! as the declaring classifier; a package property and a companion-block property take none. The
//! declared operands of an extension or context property's accessors follow, in Kotlin's order
//! (see [`receiver_property_accessors`]), and a setter's value comes last. The value is carried at
//! the property's declared type, so a generic property is its erased declaration type at the
//! boundary and a value-class property its projected value, the same in both files.
//!
//! Only the defining file touches storage. Its entry points are the ordinary local realization of
//! a read or a write of that property — a slot, a field, a source-written or delegated accessor, a
//! dispatch slot of an `open` member, an extension or context property's accessor — converted
//! between what that realization carries and the declared type. A package property's entry point runs the file's once-only initializer first: a
//! read observes the initialized value, and a write is not overwritten by a later initializer. A
//! companion-block property belongs to its class, not to the file, so its entry points run only the
//! local access, which initializes what the class needs. A using file evaluates the receiver and
//! then the assigned value before it calls.

use super::super::*;
use krusty::backend::receiver_property_accessors::{self, ReceiverAccessors};
use krusty::fir::{DeclarationFlags, PropertyId};

/// The checked declaration facts the plan reads. A defining file reads them from its own checked
/// declaration and layout, a using file from the module record; both copy them from one
/// declaration header, so the two views agree.
struct PropertyDeclaration {
    property: PropertyId,
    ty: Ty,
    owner: Option<Owner>,
    /// The context parameters, then the extension receiver: what the accessors take beyond a
    /// dispatch receiver.
    parameters: Vec<Ty>,
    /// A property of its owner's `companion { }` block: a static of the owner, read and written
    /// with no receiver.
    companion_block: bool,
    flags: DeclarationFlags,
}

#[derive(Clone, Copy)]
struct Owner {
    classifier: TypeName,
    kind: OwnerKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OwnerKind {
    /// A class, an object, or an enum: a receiver whose storage the declaring file lays out.
    Concrete,
    /// A value class: a concrete receiver carried as its projected value.
    Value,
    Interface,
    Annotation,
}

/// Where the property lives, which decides the receiver its entry points take.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum PropertyPlacement {
    /// A package-level property: no receiver, and the declaring file initializes first.
    Package,
    /// A member: the receiver is an instance of `owner`.
    Member { owner: TypeName },
    /// A property of a classifier's `companion { }` block: no receiver, and no file initializer.
    CompanionBlock,
}

/// The one ABI both files use for a module property.
#[derive(Clone)]
pub(in super::super) struct PropertyAbi {
    pub(in super::super) property: PropertyId,
    pub(in super::super) placement: PropertyPlacement,
    /// The accessors' declared operands after any dispatch receiver: the context parameters, then
    /// the extension receiver.
    pub(in super::super) parameters: Vec<Ty>,
    /// The declared type: what the getter returns and the setter takes.
    pub(in super::super) ty: Ty,
    pub(in super::super) writable: bool,
}

impl PropertyAbi {
    /// The classifier a member property belongs to.
    pub(in super::super) fn owner(&self) -> Option<TypeName> {
        match self.placement {
            PropertyPlacement::Member { owner } => Some(owner),
            PropertyPlacement::Package | PropertyPlacement::CompanionBlock => None,
        }
    }

    fn receiver(&self) -> Option<Ty> {
        match self.placement {
            PropertyPlacement::Package | PropertyPlacement::CompanionBlock => None,
            PropertyPlacement::Member { owner } => Some(Ty::obj_name(owner)),
        }
    }

    fn getter_parameters(&self) -> Vec<Ty> {
        self.receiver()
            .into_iter()
            .chain(self.parameters.iter().copied())
            .collect()
    }

    fn setter_parameters(&self) -> Vec<Ty> {
        let mut parameters = self.getter_parameters();
        parameters.push(self.ty);
        parameters
    }

    fn getter_symbol(&self, module_name: &str) -> String {
        super::super::super::super::symbols::module_property_getter_symbol(
            module_name,
            self.property,
        )
    }

    fn setter_symbol(&self, module_name: &str) -> String {
        super::super::super::super::symbols::module_property_setter_symbol(
            module_name,
            self.property,
        )
    }
}

/// The plan for one declaration, or why another file cannot use it through this ABI.
fn plan(declaration: &PropertyDeclaration) -> Result<PropertyAbi, Unsupported> {
    let flags = declaration.flags;
    if flags.has(DeclarationFlags::EXPECT) {
        return Err("a cross-file `expect` property".into());
    }
    let placement = match declaration.owner {
        _ if declaration.companion_block => PropertyPlacement::CompanionBlock,
        None => PropertyPlacement::Package,
        Some(owner) => match owner.kind {
            // The declaring file's entry point reads through the receiver's interface table,
            // so an implementor in any file answers.
            OwnerKind::Interface if flags.has(DeclarationFlags::CONST) => {
                return Err("a cross-file interface constant".into());
            }
            OwnerKind::Annotation => {
                return Err("a cross-file annotation property".into());
            }
            // A classifier constant is folded at its uses and stored as a static of the
            // classifier, not as a member of its instance.
            OwnerKind::Concrete | OwnerKind::Value if flags.has(DeclarationFlags::CONST) => {
                return Err("a cross-file classifier constant".into());
            }
            // A value class's members take the projected receiver, which the accessor entry of
            // an extension or context property does not carry yet.
            OwnerKind::Value if !declaration.parameters.is_empty() => {
                return Err("a cross-file extension or context property of a value class".into());
            }
            OwnerKind::Concrete | OwnerKind::Value | OwnerKind::Interface => {
                PropertyPlacement::Member {
                    owner: owner.classifier,
                }
            }
        },
    };
    Ok(PropertyAbi {
        property: declaration.property,
        placement,
        parameters: declaration.parameters.clone(),
        ty: declaration.ty,
        writable: flags.has(DeclarationFlags::MUTABLE),
    })
}

impl FileLowering<'_> {
    /// Whether this property is owned by another source file. The module-reference table also
    /// contains declarations copied for uses in their own file, so presence alone is not an
    /// ownership test.
    pub(in super::super) fn is_imported_property(&self, target: &PropertyId) -> bool {
        self.ir
            .referenced_module_properties
            .get(target)
            .is_some_and(|property| property.source.source != self.source)
    }

    /// The plan for a property declared in another file, from the module record common lowering
    /// copied into this file.
    pub(in super::super) fn imported_property(
        &self,
        target: &PropertyId,
    ) -> Result<PropertyAbi, Unsupported> {
        let record = self
            .ir
            .referenced_module_properties
            .get(target)
            .ok_or_else(|| "a cross-file property with no module record".to_string())?;
        let owner = record
            .owner
            .map(|classifier| {
                let kind = match record.owner_kind {
                    Some(krusty::ir::IrClassifierKind::Interface) => OwnerKind::Interface,
                    Some(krusty::ir::IrClassifierKind::Annotation) => OwnerKind::Annotation,
                    Some(krusty::ir::IrClassifierKind::Class)
                        if self.values.is_value_class(classifier) =>
                    {
                        OwnerKind::Value
                    }
                    Some(
                        krusty::ir::IrClassifierKind::Class
                        | krusty::ir::IrClassifierKind::Object
                        | krusty::ir::IrClassifierKind::Enum,
                    ) => OwnerKind::Concrete,
                    None => {
                        return Err(format!(
                            "a module property owned by a classifier of no recorded kind (`{}`)",
                            record.name
                        ))
                    }
                };
                Ok(Owner { classifier, kind })
            })
            .transpose()?;
        let companion_block = matches!(
            record.placement,
            krusty::ir::IrStaticPlacement::CompanionBlock { .. }
        );
        let declaration = PropertyDeclaration {
            property: *target,
            ty: record.ty,
            owner,
            parameters: receiver_property_accessors::record_parameters(record),
            companion_block,
            flags: record.flags,
        };
        plan(&declaration)
    }

    /// The checked shape of a property this file declares, when another file can name it at all.
    ///
    /// A property of a local or anonymous class, or of an enum entry's body, is reached only from
    /// the code that declares it, and no other file holds a module record for it.
    fn declared_property(&self, property: PropertyId) -> Option<PropertyDeclaration> {
        let checked = self.ir.checked_properties.get(&property)?;
        let owner = match checked.class {
            None => None,
            Some(class) => {
                let class = &self.ir.classes[class as usize];
                if class.is_local_class
                    || class.is_anonymous_object
                    || class.is_enum_entry
                    || !class.is_source_declared
                {
                    return None;
                }
                let kind = if class.is_annotation {
                    OwnerKind::Annotation
                } else if class.is_interface {
                    OwnerKind::Interface
                } else if self.values.is_value_class(class.fq_name) {
                    OwnerKind::Value
                } else {
                    OwnerKind::Concrete
                };
                Some(Owner {
                    classifier: class.fq_name,
                    kind,
                })
            }
        };
        let parameters = self
            .ir
            .local_property_layouts
            .get(&property)
            .map(receiver_property_accessors::layout_parameters)
            .unwrap_or_default();
        Some(PropertyDeclaration {
            property,
            ty: checked.ty,
            owner,
            parameters,
            companion_block: checked.flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER),
            flags: checked.flags,
        })
    }

    /// Define the getter, and the setter of a `var`, for every property this file declares whose
    /// plan another file can use.
    ///
    /// A supported plan whose local layout does not have the plan's shape is an internal
    /// completeness error: another file may already import the entry point it promises.
    pub(in super::super) fn define_property_entry_points(
        &mut self,
        file_init: FuncId,
    ) -> Result<(), Unsupported> {
        let mut properties: Vec<PropertyId> = self.ir.checked_properties.keys().copied().collect();
        properties.sort_by_key(|property| property.raw());
        for property in properties {
            let Some(declaration) = self.declared_property(property) else {
                continue;
            };
            let Ok(abi) = plan(&declaration) else {
                continue;
            };
            let name = self.ir.checked_properties[&property].name.clone();
            let realization = self.local_realization(&abi, &name)?;
            self.define_property_getter(&abi, realization, file_init, &name)?;
            if abi.writable {
                self.define_property_setter(&abi, realization, file_init, &name)?;
            }
        }
        Ok(())
    }

    /// Where this file realizes a property it exports, checked against the plan's placement.
    fn local_realization(
        &self,
        abi: &PropertyAbi,
        name: &str,
    ) -> Result<LocalRealization, Unsupported> {
        let layout = self.ir.local_property_layouts.get(&abi.property);
        if !abi.parameters.is_empty() {
            return self.local_accessors(abi, layout, name);
        }
        match (abi.placement, layout) {
            (
                PropertyPlacement::Package,
                Some(
                    IrLocalPropertyLayout::TopLevelStorage {
                        qualifier: None, ..
                    }
                    | IrLocalPropertyLayout::TopLevelAccessor { .. },
                ),
            ) => Ok(LocalRealization::Package),
            (
                PropertyPlacement::CompanionBlock,
                Some(
                    IrLocalPropertyLayout::TopLevelStorage {
                        qualifier: None, ..
                    }
                    | IrLocalPropertyLayout::TopLevelAccessor { receiver: None, .. },
                ),
            ) => Ok(LocalRealization::CompanionBlock),
            (
                PropertyPlacement::Member { owner },
                Some(IrLocalPropertyLayout::Member {
                    class,
                    property,
                    owner: declared,
                    ..
                }),
            ) if *declared == owner => Ok(LocalRealization::Member {
                class: *class,
                index: *property as usize,
                value_class: self.values.is_value_class(owner),
            }),
            _ => Err(format!(
                "internal: the module property `{name}` has no local layout of its planned shape"
            )
            .into()),
        }
    }

    /// The accessors through which this file realizes an exported property that takes declared
    /// operands, checked against the plan: the same owner, and accessors whose declared parameters
    /// are the plan's.
    fn local_accessors(
        &self,
        abi: &PropertyAbi,
        layout: Option<&IrLocalPropertyLayout>,
        name: &str,
    ) -> Result<LocalRealization, Unsupported> {
        let mismatch = || {
            Unsupported::from(format!(
                "internal: the module property `{name}` has no local accessors of its planned shape"
            ))
        };
        let accessors = layout
            .and_then(|layout| ReceiverAccessors::of_layout(layout).ok())
            .ok_or_else(mismatch)?;
        let owner = match abi.placement {
            PropertyPlacement::Member { owner } => Some(owner),
            PropertyPlacement::Package | PropertyPlacement::CompanionBlock => None,
        };
        let declared = |function: FunId, value: Option<Ty>| {
            let mut expected = abi.parameters.clone();
            expected.extend(value);
            self.ir.functions[function as usize].params == expected
        };
        if accessors.owner != owner
            || !declared(accessors.getter, None)
            || accessors.setter.is_some() != abi.writable
            || accessors
                .setter
                .is_some_and(|setter| !declared(setter, Some(abi.ty)))
        {
            return Err(mismatch());
        }
        Ok(LocalRealization::Accessors {
            accessors,
            initialize_file: abi.placement == PropertyPlacement::Package,
        })
    }

    fn define_property_getter(
        &mut self,
        abi: &PropertyAbi,
        realization: LocalRealization,
        file_init: FuncId,
        name: &str,
    ) -> Result<(), Unsupported> {
        let symbol = abi.getter_symbol(self.module_name);
        let signature = self.signature_of(&abi.getter_parameters(), abi.ty)?;
        let id = self
            .module
            .declare_function(&symbol, Linkage::Hidden, &signature)
            .map_err(|error| format!("declaring `{symbol}` ({error})"))?;
        let (target, ty) = (abi.property, abi.ty);
        let name = name.to_string();
        self.emit_function(id, signature, ty, &symbol, &mut |body, params| {
            let produced = match realization {
                LocalRealization::Accessors {
                    accessors,
                    initialize_file,
                } => {
                    if initialize_file {
                        let init = body.func_ref(file_init);
                        body.emit_call(init, &[])?;
                        if body.terminated {
                            return Ok(());
                        }
                    }
                    let getter = accessors.getter;
                    let value = body.call_accessor_entry(accessors, getter, params)?;
                    value.map(|value| (value, body.file.ir.functions[getter as usize].ret))
                }
                LocalRealization::Package => {
                    let init = body.func_ref(file_init);
                    body.emit_call(init, &[])?;
                    if body.terminated {
                        return Ok(());
                    }
                    body.top_level_read_typed(&target)?
                }
                LocalRealization::CompanionBlock => body.top_level_read_typed(&target)?,
                LocalRealization::Member {
                    class,
                    index,
                    value_class: true,
                } => body.value_property_read_typed(class, index, params[0])?,
                LocalRealization::Member { class, index, .. } => {
                    body.property_read_typed(class, index, params[0])?
                }
            };
            if body.terminated {
                return Ok(());
            }
            let Some((value, produced)) = produced else {
                return Err(format!("a read of `{name}` produced no value").into());
            };
            let Some(value) = body.convert(value, Some(produced), ty)? else {
                return Err(format!("a read of `{name}` produced no value").into());
            };
            body.builder.ins().return_(&[value]);
            body.terminate();
            Ok(())
        })
    }

    fn define_property_setter(
        &mut self,
        abi: &PropertyAbi,
        realization: LocalRealization,
        file_init: FuncId,
        name: &str,
    ) -> Result<(), Unsupported> {
        let symbol = abi.setter_symbol(self.module_name);
        let signature = self.signature_of(&abi.setter_parameters(), Ty::Unit)?;
        let id = self
            .module
            .declare_function(&symbol, Linkage::Hidden, &signature)
            .map_err(|error| format!("declaring `{symbol}` ({error})"))?;
        let (target, ty) = (abi.property, abi.ty);
        let name = name.to_string();
        self.emit_function(id, signature, Ty::Unit, &symbol, &mut |body, params| {
            match realization {
                LocalRealization::Accessors {
                    accessors,
                    initialize_file,
                } => {
                    if initialize_file {
                        let init = body.func_ref(file_init);
                        body.emit_call(init, &[])?;
                        if body.terminated {
                            return Ok(());
                        }
                    }
                    let setter = accessors.accessor(true)?;
                    body.call_accessor_entry(accessors, setter, params)?;
                }
                LocalRealization::Package => {
                    let init = body.func_ref(file_init);
                    body.emit_call(init, &[])?;
                    if body.terminated {
                        return Ok(());
                    }
                    let stored = body.top_level_written_ty(&target)?;
                    let Some(value) = body.convert(params[0], Some(ty), stored)? else {
                        return Err(format!("a `Unit` value assigned to `{name}`").into());
                    };
                    body.top_level_write_value(&target, value)?;
                }
                LocalRealization::CompanionBlock => {
                    let stored = body.top_level_written_ty(&target)?;
                    let Some(value) = body.convert(params[0], Some(ty), stored)? else {
                        return Err(format!("a `Unit` value assigned to `{name}`").into());
                    };
                    body.top_level_write_value(&target, value)?;
                }
                LocalRealization::Member {
                    class,
                    index,
                    value_class: true,
                } => {
                    body.value_property_write_of(class, index, params[0], params[1])?;
                }
                LocalRealization::Member { class, index, .. } => {
                    let stored = body.written_property_ty(class, index)?;
                    let Some(value) = body.convert(params[1], Some(ty), stored)? else {
                        return Err(format!("a `Unit` value assigned to `{name}`").into());
                    };
                    body.property_write_of(class, index, params[0], value)?;
                }
            }
            if body.terminated {
                return Ok(());
            }
            body.builder.ins().return_(&[]);
            body.terminate();
            Ok(())
        })
    }
}

/// How the defining file realizes an exported property locally.
#[derive(Clone, Copy)]
enum LocalRealization {
    Package,
    /// A companion-block property: the file's own access, with no file initializer first.
    CompanionBlock,
    Member {
        class: ClassId,
        index: usize,
        value_class: bool,
    },
    /// An extension or context property: a call of its accessor, after the file initializer for
    /// a package property.
    Accessors {
        accessors: ReceiverAccessors,
        initialize_file: bool,
    },
}

impl BodyLowering<'_, '_, '_> {
    /// Forward an entry point's parameters to the local accessor `function`: the owner's instance
    /// first for a member, then the declared operands (and a setter's value), which the plan
    /// checked are the accessor's own parameters.
    fn call_accessor_entry(
        &mut self,
        accessors: ReceiverAccessors,
        function: FunId,
        params: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        let (dispatch, arguments) = match accessors.owner {
            Some(owner) => (Some((owner, params[0])), &params[1..]),
            None => (None, params),
        };
        let value = self.call_receiver_accessor(function, dispatch, arguments)?;
        if self.terminated {
            return Ok(None);
        }
        Ok(value)
    }

    /// Read a property another file of this module declares, through its getter entry point.
    /// `declared` are the context arguments, then the extension receiver, of an extension or
    /// context property.
    pub(in super::super) fn module_property_read(
        &mut self,
        target: &PropertyId,
        receiver: Option<u32>,
        declared: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let abi = self.file.imported_property(target)?;
        let Some(arguments) = self.module_property_operands(&abi, receiver, declared)? else {
            return Ok(None);
        };
        let id = self.file.import(
            &abi.getter_symbol(self.file.module_name),
            &abi.getter_parameters(),
            abi.ty,
        )?;
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    /// Assign a property another file of this module declares, through its setter entry point.
    ///
    /// The receiver is evaluated first and the value next, which is Kotlin's order for
    /// `obj.prop = expr`. A package property's file initializer runs inside the setter, after
    /// both: a `putstatic` evaluates its value, then initializes the declaring class, then stores.
    pub(in super::super) fn module_property_write(
        &mut self,
        target: &PropertyId,
        receiver: Option<u32>,
        declared: &[u32],
        value: u32,
    ) -> Result<(), Unsupported> {
        let abi = self.file.imported_property(target)?;
        if !abi.writable {
            return Err("a read-only cross-file property was written"
                .to_string()
                .into());
        }
        let Some(mut arguments) = self.module_property_operands(&abi, receiver, declared)? else {
            return Ok(());
        };
        let value = self.coerce(value, abi.ty)?;
        if self.terminated {
            return Ok(());
        }
        let Some(value) = value else {
            return Err("a `Unit` value assigned to a cross-file property"
                .to_string()
                .into());
        };
        arguments.push(value);
        let id = self.file.import(
            &abi.setter_symbol(self.file.module_name),
            &abi.setter_parameters(),
            Ty::Unit,
        )?;
        let func_ref = self.func_ref(id);
        self.emit_call(func_ref, &arguments)?;
        Ok(())
    }

    /// The operands of an entry point before a setter's value: the receiver at the declaring
    /// classifier's carrier, then the declared operands at their declared types, evaluated in that
    /// order. `None` when evaluating one left the block.
    fn module_property_operands(
        &mut self,
        abi: &PropertyAbi,
        receiver: Option<u32>,
        declared: &[u32],
    ) -> Result<Option<Vec<Value>>, Unsupported> {
        if declared.len() != abi.parameters.len() {
            return Err(declined!(
                "a cross-file accessor taking {} operands for {} parameters",
                declared.len(),
                abi.parameters.len()
            ));
        }
        let Some(mut operands) = self.module_property_receiver(abi, receiver)? else {
            return Ok(None);
        };
        for (operand, ty) in declared.iter().zip(&abi.parameters) {
            let value = self.coerce(*operand, *ty)?;
            if self.terminated {
                return Ok(None);
            }
            let Some(value) = value else {
                return Err("a `Unit` operand of a cross-file property accessor"
                    .to_string()
                    .into());
            };
            operands.push(value);
        }
        Ok(Some(operands))
    }

    /// The receiver operand of an entry point, at the declaring classifier's carrier. `None`
    /// when evaluating it left the block.
    fn module_property_receiver(
        &mut self,
        abi: &PropertyAbi,
        receiver: Option<u32>,
    ) -> Result<Option<Vec<Value>>, Unsupported> {
        match (abi.receiver(), receiver) {
            (None, None) => Ok(Some(Vec::new())),
            (Some(ty), Some(receiver)) => {
                let value = self.coerce(receiver, ty)?;
                if self.terminated {
                    return Ok(None);
                }
                let Some(value) = value else {
                    return Err("a `Unit` receiver of a cross-file property"
                        .to_string()
                        .into());
                };
                Ok(Some(vec![value]))
            }
            (None, Some(_)) => Err("a cross-file package property read through a receiver"
                .to_string()
                .into()),
            (Some(_), None) => Err("a receiver-less access to a cross-file member property"
                .to_string()
                .into()),
        }
    }

    /// Whether the entry points of a property another file declares take a receiver.
    pub(in super::super) fn module_property_has_receiver(
        &self,
        target: &PropertyId,
    ) -> Result<bool, Unsupported> {
        Ok(self.file.imported_property(target)?.receiver().is_some())
    }

    /// Read a property another file of this module declares for a reference to it, which holds its
    /// receiver as an evaluated value rather than an expression.
    pub(in super::super) fn module_property_get_of(
        &mut self,
        target: &PropertyId,
        receiver: Option<Value>,
    ) -> Result<Option<Value>, Unsupported> {
        let abi = self.file.imported_property(target)?;
        let arguments = module_property_reference_operands(&abi, receiver)?;
        let id = self.file.import(
            &abi.getter_symbol(self.file.module_name),
            &abi.getter_parameters(),
            abi.ty,
        )?;
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    /// Assign a property another file of this module declares for a reference to it; `value` is
    /// already at the declared type.
    pub(in super::super) fn module_property_set_of(
        &mut self,
        target: &PropertyId,
        receiver: Option<Value>,
        value: Value,
    ) -> Result<(), Unsupported> {
        let abi = self.file.imported_property(target)?;
        if !abi.writable {
            return Err("a read-only cross-file property was written"
                .to_string()
                .into());
        }
        let mut arguments = module_property_reference_operands(&abi, receiver)?;
        arguments.push(value);
        let id = self.file.import(
            &abi.setter_symbol(self.file.module_name),
            &abi.setter_parameters(),
            Ty::Unit,
        )?;
        let func_ref = self.func_ref(id);
        self.emit_call(func_ref, &arguments)?;
        Ok(())
    }

    /// The type a read of a property declared in another file produces: the declared type the
    /// getter returns. A consumer adapts it to its own use-site type the way it adapts a read of a
    /// property this file declares.
    pub(in super::super) fn module_property_ty(&self, target: &PropertyId) -> Option<Ty> {
        self.file.imported_property(target).ok().map(|abi| abi.ty)
    }
}

/// The entry-point operands a reference passes: its receiver, which the declaring classifier's
/// carrier already holds, and none of the declared operands a reference cannot carry.
fn module_property_reference_operands(
    abi: &PropertyAbi,
    receiver: Option<Value>,
) -> Result<Vec<Value>, Unsupported> {
    if !abi.parameters.is_empty() {
        return Err(declined!(
            "a reference to a cross-file property taking accessor operands"
        ));
    }
    match (abi.receiver(), receiver) {
        (None, None) => Ok(Vec::new()),
        (Some(_), Some(receiver)) => Ok(vec![receiver]),
        _ => Err(declined!(
            "a reference to a cross-file property whose receiver does not match its placement"
        )),
    }
}
