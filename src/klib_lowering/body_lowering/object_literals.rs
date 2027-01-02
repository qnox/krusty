//! Prepared object literals.
//!
//! kotlinc serializes an object expression inside an inline function as a block whose origin is
//! `OBJECT_LITERAL`: the local class, then a call of its constructor. The class's members still
//! read the inline function's parameters. Checked FIR stores each of those reads as a constructor
//! field and reads the field, which is the class an inlined call copies. This module lowers that
//! shape. A local class written as its own statement is lowered where it is declared, and each
//! construction of it passes the values it captures and its constructor's arguments.

use super::super::class_initialization::record_initializer;
use super::super::function_type_invoke::InvokeImplementation;
use super::super::same_library_class::MemberOverride;
use super::{mismatch, unsupported, BodyLowering, KlibBodyDeclineReason, Lowered};
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{
    ClassId, ExprId, FunId, IrClass, IrConstructorCapture, IrConstructorTarget, IrCtorArg,
    IrCtorParameterProvenance, IrExpr, IrField, IrFunction, IrFunctionOverride, IrProperty,
    IrPropertyOverride,
};
use crate::libraries::{KlibAccessorRole, KlibDependencyCallable};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrClass, KlibIrClassId, KlibIrExprId, KlibIrExprKind, KlibIrField, KlibIrFunction,
    KlibIrMember, KlibIrMemberAccess, KlibIrStatement, KlibIrType,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol};
use crate::types::{ContextParameterKind, Ty, TypeName};

/// One enclosing value a class's instance stores: a value an object literal's constructor
/// captures, or the outer instance an inner class's constructor receives.
#[derive(Clone, Copy)]
pub(super) struct CaptureField {
    pub(super) class: ClassId,
    pub(super) index: u32,
    pub(super) class_name: TypeName,
    /// The field holds the instance of the class enclosing an inner class.
    pub(super) outer_instance: bool,
    /// The element type of the shared cell the field holds, for a captured `var`.
    pub(super) cell: Option<Ty>,
}

/// A superclass constructor argument slot of an object literal: either a provided value read back
/// from the anonymous class's forwarded prefix parameters, or an omitted parameter defaulted by
/// the superclass constructor entry.
enum SuperForwardSlot {
    Forwarded(usize),
    Omitted(Ty),
}

/// An object literal's delegation to a superclass constructor: the provided operands evaluated where
/// the object is constructed, the slot mapping (provided or omitted) for the superclass
/// constructor's frame, the omitted value-parameter ordinals, the constructor's declared
/// parameters, and the constructor itself.
struct SuperclassForwards {
    operands: Vec<(ExprId, Ty)>,
    slots: Vec<SuperForwardSlot>,
    defaults: Vec<u32>,
    params: Vec<Ty>,
    target: IrConstructorTarget,
    /// The provider's constructor, when the target lays the superclass out itself.
    external: Option<crate::ir::IrExternalConstructorTarget>,
}

impl SuperclassForwards {
    /// A delegation to `Any`'s constructor, which forwards nothing.
    fn none() -> Self {
        Self {
            operands: Vec::new(),
            slots: Vec::new(),
            defaults: Vec::new(),
            params: Vec::new(),
            target: IrConstructorTarget::UNRESTRICTED_PRIMARY,
            external: None,
        }
    }
}

/// A local class whose members are lowered: what one construction of it passes.
#[derive(Clone)]
pub(super) struct LocalClass {
    owner: TypeName,
    captures: Vec<Capture>,
    operands: Vec<(ExprId, Ty)>,
    prefix_count: u32,
    /// The types of the value parameters its constructor declares, which follow the prefix.
    parameters: Vec<Ty>,
}

impl LocalClass {
    /// The enclosing values each construction passes.
    pub(super) fn captured_symbols(&self) -> impl Iterator<Item = &KlibIrSymbol> {
        self.captures.iter().map(|capture| &capture.symbol)
    }
}

/// The fields an object literal's properties with storage add after its captured values.
struct ObjectStorage<'a> {
    /// The serialized declaration of the object's class.
    declaring: &'a KlibIrSymbol,
    first_index: u32,
    fields: Vec<(&'a KlibIrSymbol, Ty, bool)>,
    /// The object's properties with a backing field, each with that field.
    properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
    /// The constructor slots the captured values and superclass operands take.
    prefix_count: u32,
    /// The value parameters the constructor declares, which its initializers read.
    constructor_parameters: Vec<(&'a KlibIrSymbol, Ty)>,
}

/// A member an object literal declares, which its own bodies call.
#[derive(Clone)]
pub(super) struct ObjectMember {
    fun: FunId,
    owner: TypeName,
    params: Vec<Ty>,
    ret: Ty,
    /// The property this member is the getter of, recorded from its declaration.
    property: Option<Box<str>>,
}

impl ObjectMember {
    /// The call shape of the member, as of any function this unit lowers.
    pub(super) fn linked(&self) -> super::LinkedCallee {
        super::LinkedCallee {
            callee: crate::ir::Callee::local(self.fun),
            receiver: Some(Ty::obj_name(self.owner)),
            params: self.params.clone(),
            ret: self.ret,
            context_count: 0,
            singleton_dispatch: None,
            type_parameters: Vec::new(),
            type_parameter_bounds: Some(Vec::new()),
            class_type_parameters: Vec::new(),
            parameter_defaults: Vec::new(),
            vararg: None,
            edge: super::super::CallEdge::default(),
        }
    }
}

#[derive(Clone)]
struct Capture {
    symbol: KlibIrSymbol,
    name: String,
    ty: Ty,
    crossinline: Option<u32>,
    /// What the capture is when it holds a receiver rather than a value.
    receiver: Option<crate::ir::IrCapturedReceiver>,
    /// The capture holds the shared cell of a captured `var`, whose element is of type `ty`.
    cell: bool,
}

impl<'a> BodyLowering<'a> {
    /// The read-only property of an object literal being lowered whose getter is `getter`, which
    /// a delegate reference to it names.
    pub(super) fn object_property(
        &self,
        getter: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Option<super::EmittedProperty> {
        let member = self.object_members.get(getter)?;
        let name = member.property.clone()?;
        Some(super::EmittedProperty {
            name,
            getter: member.fun,
            owner: Some(Ty::obj_name(member.owner)),
            ret: member.ret,
        })
    }

    pub(super) fn object_literal(&mut self, statements: &[KlibIrStatement]) -> Lowered<ExprId> {
        if let [KlibIrStatement::Expression(composite), KlibIrStatement::Expression(construction)] =
            statements
        {
            if matches!(
                &self.arena.expr(*composite).kind,
                KlibIrExprKind::Composite { statements, .. } if statements.is_empty()
            ) {
                return self.construct_declared_local_class(*construction);
            }
        }
        let [KlibIrStatement::Class(class_id), KlibIrStatement::Expression(construction)] =
            statements
        else {
            return unsupported("an object literal of another shape");
        };
        self.require_argumentless_construction(*construction)?;
        let local = self.declare_local_class(*class_id)?;
        if !local.parameters.is_empty() {
            return Err(mismatch(
                "an object literal's constructor declares value parameters",
            ));
        }
        self.construct_local_class(&local, Vec::new())
    }

    /// A local class declared as a statement of its own: its members are lowered where it is
    /// declared and each later construction of it, which may sit inside another local class's
    /// member, passes the values it captures.
    pub(super) fn local_class_statement(&mut self, class_id: KlibIrClassId) -> Lowered<ExprId> {
        let local = self.declare_local_class(class_id)?;
        if !local.operands.is_empty() {
            return unsupported("a local class whose superclass constructor takes arguments");
        }
        let constructor = self
            .arena
            .class(class_id)
            .members
            .iter()
            .find_map(|member| match member {
                KlibIrMember::Function(id) if self.arena.function(*id).constructor => {
                    Some(self.arena.function(*id).base.symbol.signature.clone())
                }
                _ => None,
            })
            .ok_or_else(|| mismatch("a local class declares no constructor"))?;
        self.local_classes.insert(constructor, local);
        Ok(self.ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        }))
    }

    /// The construction of a local class an earlier statement of this body declared.
    pub(super) fn construct_declared_local_class(
        &mut self,
        construction: KlibIrExprId,
    ) -> Lowered<ExprId> {
        let KlibIrExprKind::ConstructorCall { access, .. } = &self.arena.expr(construction).kind
        else {
            return unsupported("an object literal of another shape");
        };
        let Some(local) = self.local_classes.get(&access.symbol.signature).cloned() else {
            return unsupported("a construction of a local class declared elsewhere");
        };
        let values = match &access.arguments {
            crate::metadata::klib_ir::tree::KlibIrArguments::Flat(values)
            | crate::metadata::klib_ir::tree::KlibIrArguments::Split {
                dispatch_receiver: None,
                extension_receiver: None,
                values,
            } => values,
            crate::metadata::klib_ir::tree::KlibIrArguments::Split { .. } => {
                return Err(mismatch("a local class construction passes a receiver"))
            }
        };
        if values.len() != local.parameters.len() {
            return Err(mismatch(
                "a local class construction passes another number of arguments than its \
                 constructor declares",
            ));
        }
        // Each argument is evaluated where the class is constructed, in the order the call
        // passes it.
        let mut arguments = Vec::with_capacity(values.len());
        for (value, ty) in values.iter().zip(&local.parameters) {
            let Some(value) = value else {
                return unsupported("a local class construction omitting an argument");
            };
            arguments.push((self.operand(*value, *ty)?, *ty));
        }
        self.construct_local_class(&local, arguments)
    }

    fn require_argumentless_construction(&self, construction: KlibIrExprId) -> Lowered<()> {
        match &self.arena.expr(construction).kind {
            KlibIrExprKind::ConstructorCall { access, .. }
                if matches!(
                    access.arguments,
                    crate::metadata::klib_ir::tree::KlibIrArguments::Flat(ref values)
                        if values.is_empty()
                ) || matches!(
                    access.arguments,
                    crate::metadata::klib_ir::tree::KlibIrArguments::Split {
                        dispatch_receiver: None,
                        extension_receiver: None,
                        ref values,
                    } if values.is_empty()
                ) =>
            {
                Ok(())
            }
            KlibIrExprKind::ConstructorCall { .. } => {
                unsupported("an object literal constructor passes arguments")
            }
            _ => unsupported("an object literal of another shape"),
        }
    }

    /// Declares the local class `class_id` and lowers its members, which read the values the
    /// class captures through its constructor fields.
    fn declare_local_class(&mut self, class_id: KlibIrClassId) -> Lowered<LocalClass> {
        let class_id = &class_id;
        let arena = self.arena;
        let class = arena.class(*class_id);
        let delegation = self.prepared_constructor(class)?;
        let parameters = self.constructor_parameters(class)?;
        let captures = self.captures_of(class)?;
        let (superclass, interfaces, supertypes) = self.supertypes(class)?;
        let forwarded = match delegation {
            Some(access) => self.superclass_forwards(&access, superclass, &supertypes)?,
            None => SuperclassForwards::none(),
        };
        if !parameters.is_empty() && !forwarded.operands.is_empty() {
            // The superclass operands are evaluated where the class is constructed, which the
            // constructor's own parameters are not.
            return unsupported(
                "a local class with constructor parameters whose superclass constructor takes \
                 arguments",
            );
        }
        let class_name = self
            .linker
            .local_class(&class.base.symbol.signature)?
            .ok_or_else(|| mismatch("an object literal names no class in its library"))?;
        let mut declared = IrClass::synthetic(class_name);
        declared.declaration_context = Some(crate::ir::IrClassDeclarationContext::Executable);
        declared.enclosure = Some(crate::ir::IrEnclosure::Function(self.function.function));
        declared.is_source_declared = true;
        let source_name = (class.name != crate::ir::IrSiteClassName::ANONYMOUS_OBJECT)
            .then_some(class.name.as_str());
        declared.is_anonymous_object = source_name.is_none();
        declared.site_name =
            self.linker
                .site_container()
                .map(|container| crate::ir::IrSiteClassName {
                    container,
                    name: class.name.as_str().into(),
                });
        declared.is_local_class = true;
        declared.superclass = superclass;
        declared.interfaces = interfaces.into();
        declared.supertypes = supertypes.clone();
        let capture_count = u32::try_from(captures.len()).expect("a capture list fits u32");
        let forward_count = u32::try_from(forwarded.operands.len()).expect("forwards fit u32");
        let prefix_count = capture_count + forward_count;
        declared.constructor_prefix_count = prefix_count;
        let parameter_count = u32::try_from(parameters.len()).expect("parameters fit u32");
        declared.ctor_param_count = prefix_count + parameter_count;
        declared.super_ctor = forwarded.target;
        // Each captured value is stored before the superclass constructor runs, as the anonymous
        // class checked FIR builds stores it.
        declared.pre_super_param_fields = (0..capture_count).map(|index| (index, index)).collect();
        declared.fields = captures
            .iter()
            .map(|capture| IrField::new(capture.name.clone(), capture.ty).with_is_final(true))
            .collect();
        // A property with storage keeps its value in a field after the captured values, stored
        // by the object's initialization.
        let mut stored = Vec::new();
        for member in &class.members {
            let (field, is_final) = match member {
                KlibIrMember::Property(property) => match &property.backing_field {
                    Some(field) => (field, property.setter.is_none()),
                    None => continue,
                },
                KlibIrMember::Field(field) => (field, true),
                _ => continue,
            };
            let ty = self.semantic(field.ty)?;
            let index = u32::try_from(declared.fields.len()).expect("a field index fits u32");
            declared
                .fields
                .push(IrField::new(field.name.clone(), ty).with_is_final(is_final));
            stored.push((field, ty, index, is_final));
        }
        declared.ctor_args = captures
            .iter()
            .enumerate()
            .map(|(index, capture)| IrCtorArg {
                name: None,
                context_kind: ContextParameterKind::None,
                ty: capture.ty,
                declared_ty: None,
                is_field: true,
                field_index: Some(u32::try_from(index).expect("a field index fits u32")),
                has_default: false,
                is_vararg: false,
                type_param: None,
                check: None,
                anonymous_super_forward: None,
                capture: Some(IrConstructorCapture {
                    source_name: capture.name.clone().into_boxed_str(),
                    receiver: capture.receiver.clone(),
                    crossinline_parameter: capture.crossinline,
                    inlined: false,
                    shared_cell: capture.cell,
                }),
                provenance: IrCtorParameterProvenance::Capture,
                capture_identity: None,
            })
            .collect();
        // A superclass constructor argument is evaluated where the object is constructed, as the
        // constructor of kotlinc's anonymous class receives it, and read back from its parameter.
        for (ordinal, (_, ty)) in forwarded.operands.iter().enumerate() {
            declared.ctor_args.push(IrCtorArg {
                name: None,
                context_kind: ContextParameterKind::None,
                ty: *ty,
                declared_ty: None,
                is_field: false,
                field_index: None,
                has_default: false,
                is_vararg: false,
                type_param: None,
                check: None,
                anonymous_super_forward: Some(
                    u32::try_from(ordinal + 1).expect("a forward ordinal fits u32"),
                ),
                capture: None,
                provenance: IrCtorParameterProvenance::Value,
                capture_identity: None,
            });
        }
        // A constructor value parameter follows the prefix and is a plain parameter: only a
        // property's initializer reads it.
        for (_, name, ty) in &parameters {
            declared.ctor_args.push(IrCtorArg {
                name: Some(name.clone()),
                context_kind: ContextParameterKind::None,
                ty: *ty,
                declared_ty: Some(*ty),
                is_field: false,
                field_index: None,
                has_default: false,
                is_vararg: false,
                type_param: None,
                check: None,
                anonymous_super_forward: None,
                capture: None,
                provenance: IrCtorParameterProvenance::Value,
                capture_identity: None,
            });
        }
        let class_id = self.ir.add_class(declared);
        // The object is typed as its bare class wherever this lowering constructs or receives it.
        self.ir
            .record_declared_class_self_type(class_name, Ty::obj_name(class_name));
        if let Some(provenance) = self.local_classifier_provenance(source_name) {
            self.ir
                .local_class_name_provenance
                .insert(class_id, provenance);
        }
        let owner = self.ir.classes[class_id as usize].fq_name_id();
        let mut capture_fields = HashMap::default();
        for (index, capture) in captures.iter().enumerate() {
            capture_fields.insert(
                capture.symbol.clone(),
                CaptureField {
                    class: class_id,
                    index: u32::try_from(index).expect("a field index fits u32"),
                    class_name: owner,
                    outer_instance: false,
                    cell: capture.cell.then_some(capture.ty),
                },
            );
            if capture.cell {
                self.ir.shared_class_capture_fields.insert(
                    (
                        class_id,
                        u32::try_from(index).expect("a field index fits u32"),
                    ),
                    capture.ty,
                );
            }
        }
        let storage = stored
            .iter()
            .map(|(field, ty, _, is_final)| (&field.base.symbol, *ty, *is_final))
            .collect::<Vec<_>>();
        let storage = ObjectStorage {
            declaring: &class.base.symbol,
            first_index: capture_count,
            fields: storage,
            properties: super::super::class_storage::backed_properties(&class.members),
            prefix_count,
            constructor_parameters: parameters
                .iter()
                .map(|(symbol, _, ty)| (*symbol, *ty))
                .collect(),
        };
        self.lower_members(
            class,
            class_id,
            owner,
            &supertypes,
            &capture_fields,
            &storage,
        )?;
        // Dispatch through an interface member the object inherits a body for reaches that body.
        self.linker
            .implement_inherited_members(self.ir, &class.base.symbol.signature, owner)?;
        self.initialize_object(class, class_id, owner, &capture_fields, &storage, &stored)?;
        let operands = forwarded.operands.clone();
        {
            let reads = forwarded
                .slots
                .into_iter()
                .map(|slot| match slot {
                    SuperForwardSlot::Forwarded(ordinal) => {
                        let slot = 1 + capture_count + u32::try_from(ordinal).expect("fits u32");
                        self.ir.add_expr(IrExpr::GetValue(slot))
                    }
                    SuperForwardSlot::Omitted(ty) => {
                        let absent = self.ir.add_expr(IrExpr::AbsentArgument { ty });
                        self.ir.set_logical_type(absent, ty);
                        absent
                    }
                })
                .collect();
            let declaration = &mut self.ir.classes[class_id as usize];
            let classifier = declaration.fq_name_id();
            declaration.super_args = reads;
            declaration.super_ctor_params = forwarded.params;
            if !forwarded.defaults.is_empty() {
                self.ir
                    .super_constructor_default_arguments
                    .insert(classifier, forwarded.defaults);
            }
            if let Some(external) = forwarded.external {
                let name = declaration.fq_name;
                self.ir.external_super_constructors.insert(name, external);
            }
        }
        Ok(LocalClass {
            owner,
            captures,
            operands,
            prefix_count,
            parameters: parameters.iter().map(|(_, _, ty)| *ty).collect(),
        })
    }

    /// The value parameters a local class's constructor declares, each with its name and type. A
    /// parameter with a default value or a `vararg` one declines.
    fn constructor_parameters(
        &self,
        class: &'a KlibIrClass,
    ) -> Lowered<Vec<(&'a KlibIrSymbol, String, Ty)>> {
        let arena = self.arena;
        let Some(constructor) = class.members.iter().find_map(|member| match member {
            KlibIrMember::Function(id) if arena.function(*id).constructor => {
                Some(arena.function(*id))
            }
            _ => None,
        }) else {
            return Ok(Vec::new());
        };
        let mut parameters = Vec::with_capacity(constructor.regular_parameters.len());
        for parameter in &constructor.regular_parameters {
            if parameter.default_value.is_some() {
                return unsupported("a local class constructor parameter with a default value");
            }
            if parameter.vararg_element_type.is_some() {
                return unsupported("a local class `vararg` constructor parameter");
            }
            parameters.push((
                &parameter.base.symbol,
                parameter.name.clone(),
                self.semantic(parameter.ty)?,
            ));
        }
        Ok(parameters)
    }

    /// One construction of a declared local class: its captured values read where it is
    /// constructed, then the superclass operands evaluated there, then the `arguments` the
    /// construction passes its constructor's value parameters.
    fn construct_local_class(
        &mut self,
        local: &LocalClass,
        arguments: Vec<(ExprId, Ty)>,
    ) -> Lowered<ExprId> {
        let mut args = Vec::with_capacity(local.captures.len());
        let mut params = Vec::with_capacity(local.captures.len());
        for capture in &local.captures {
            // A captured `var` passes its cell, which the object reads and writes through.
            let operand = match self.cell_holder(&capture.symbol) {
                Some((holder, _)) if capture.cell => holder,
                _ => self.read(&capture.symbol)?,
            };
            args.push(operand);
            params.push(capture.ty);
        }
        for (operand, ty) in local.operands.iter().chain(&arguments) {
            args.push(*operand);
            params.push(*ty);
        }
        let owner = local.owner;
        let constructed = self.ir.add_expr(IrExpr::New {
            internal: owner,
            args,
            ctor_params: Some(params),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: local.prefix_count,
        });
        // The primary constructor is the one this construction just built. Inline specialization
        // instantiates its parameters, so they need not still spell the class's declared ones.
        if self
            .ir
            .class_id_by_name(owner)
            .is_some_and(|class| self.ir.classes[class as usize].has_primary_ctor)
        {
            self.ir.construction_targets.insert(
                constructed,
                crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
            );
        }
        Ok(self.typed(constructed, Ty::obj_name(owner)))
    }

    /// The public declaration's source chain. An object literal takes the next ordinal in its
    /// function's sequence. A named local class appends its own declared name to that chain.
    fn local_classifier_provenance(
        &self,
        name: Option<&str>,
    ) -> Option<crate::ir::IrLocalClassNameProvenance> {
        let crate::metadata::klib_ir::KlibIrSignature::Public(signature) =
            &self.function.symbol.signature
        else {
            return None;
        };
        let (function, owner) = signature.declaration().segments().split_last()?;
        let package = signature
            .package()
            .segments()
            .iter()
            .fold(TypeName::ROOT, |parent, segment| {
                crate::types::type_name_child(parent, segment)
            });
        let lexical_owner = match owner.split_first() {
            None => None,
            Some((first, nested)) => {
                let owner = nested.iter().fold(
                    crate::types::type_name_child(package, first),
                    |parent, segment| crate::types::type_name_nested_child(parent, segment),
                );
                Some(match self.ir.class_id_by_name(owner) {
                    Some(class) => crate::ir::IrLocalClassOwner::Class(class),
                    None => crate::ir::IrLocalClassOwner::External(owner),
                })
            }
        };
        let source = crate::ir::IrLocalClassNameRoot::Dependency { package };
        let mut segments = vec![function.clone()];
        let ordinal = if let Some(name) = name {
            segments.push(name.to_owned());
            None
        } else {
            let last = self
                .ir
                .local_class_name_provenance
                .values()
                .filter(|known| {
                    known.source == source
                        && known.lexical_owner == lexical_owner
                        && known.segments.as_ref() == segments.as_slice()
                })
                .filter_map(|known| known.ordinal)
                .max();
            Some(last.map_or(1, |ordinal| ordinal.saturating_add(1)))
        };
        Some(crate::ir::IrLocalClassNameProvenance {
            source,
            lexical_owner,
            segments: segments.into_boxed_slice(),
            ordinal,
            parents: Box::new([]),
        })
    }

    /// Checks the members an object literal may declare, and returns the constructor's delegation
    /// to its superclass constructor unless that is `Any`'s.
    fn prepared_constructor(&self, class: &KlibIrClass) -> Lowered<Option<KlibIrMemberAccess>> {
        let mut delegation = None;
        for member in &class.members {
            match member {
                KlibIrMember::Function(id) if self.arena.function(*id).constructor => {
                    delegation = self.constructor_body(self.arena.function(*id))?;
                }
                KlibIrMember::Function(_) | KlibIrMember::Property(_) => {}
                KlibIrMember::AnonymousInitializer { .. } => {}
                KlibIrMember::Class(_) => {
                    return unsupported("a nested class in an object literal")
                }
                // The field an interface delegation (`object : I by value`) keeps its delegate in.
                KlibIrMember::Field(field) if is_delegate_field(field) => {}
                KlibIrMember::Field(_) => return unsupported("an object literal field"),
                KlibIrMember::EnumEntry(_) => return unsupported("an object literal enum entry"),
                KlibIrMember::TypeAlias(_) => {
                    return unsupported("a local type alias in an object literal")
                }
            }
        }
        Ok(delegation)
    }

    fn constructor_body(&self, function: &KlibIrFunction) -> Lowered<Option<KlibIrMemberAccess>> {
        let Some(crate::metadata::klib_ir::tree::KlibIrBody::Block(statements)) = &function.body
        else {
            return unsupported("an object literal constructor without a body");
        };
        let [KlibIrStatement::Expression(delegating), KlibIrStatement::Expression(initializer)] =
            statements.as_slice()
        else {
            return unsupported("an object literal constructor with its own statements");
        };
        let KlibIrExprKind::DelegatingConstructorCall(access) = &self.arena.expr(*delegating).kind
        else {
            return unsupported("an object literal constructor with its own statements");
        };
        let crate::metadata::klib_ir::KlibIrSignature::Public(callee) = &access.symbol.signature
        else {
            return unsupported("an object literal constructor with its own statements");
        };
        let package = callee.package().segments();
        let declaration = callee.declaration().segments();
        let any = package.len() == 1
            && package.first().map(String::as_str) == Some("kotlin")
            && declaration.first().map(String::as_str) == Some("Any");
        if !matches!(
            self.arena.expr(*initializer).kind,
            KlibIrExprKind::InstanceInitializerCall(_)
        ) {
            return unsupported("an object literal constructor with its own statements");
        }
        Ok((!any).then(|| access.clone()))
    }

    /// Lowers the arguments of an object literal's superclass constructor call where the object is
    /// constructed. kotlinc's anonymous class receives each as a constructor parameter, and its
    /// `super(...)` reads the parameter back.
    fn superclass_forwards(
        &mut self,
        access: &KlibIrMemberAccess,
        superclass: TypeName,
        supertypes: &[Ty],
    ) -> Lowered<SuperclassForwards> {
        let ty = supertypes
            .iter()
            .copied()
            .find(|ty| ty.non_null().kotlin_class_internal() == Some(superclass))
            .ok_or_else(|| mismatch("an object literal delegates to a class it does not extend"))?;
        let operands =
            self.constructor_operands(access, 0, ty, super::ConstructorRole::Delegation)?;
        if operands.declaration.classifier != superclass || operands.local_target.is_some() {
            return Err(mismatch(
                "an object literal delegates to another class than its superclass",
            ));
        }
        // A superclass this library realizes is reached by the constructor place materialization
        // recorded. One the target lays out itself is reached by the provider's constructor, as a
        // source class extending it is.
        let (ordinal, external) = match self.ir.class_id_by_name(superclass) {
            Some(parent) => {
                let ordinal = if let Some(target) = operands.materialized {
                    target.ordinal
                } else if self.ir.classes[parent as usize].has_primary_ctor {
                    0
                } else {
                    return Err(mismatch(
                        "a delegation to a superclass without a primary constructor names no \
                         selected constructor",
                    ));
                };
                (ordinal, None)
            }
            None => {
                // The target lays out only a class it represents; any other superclass must be
                // one a support unit materializes for the object to extend.
                if !operands.declaration.class_emits_members
                    && !self.linker.target_represents(superclass)
                {
                    return unsupported(
                        "an object literal extending a dependency class no unit materializes",
                    );
                }
                (
                    0,
                    operands
                        .external_target
                        .map(crate::ir::IrExternalConstructorTarget::unresolved),
                )
            }
        };
        let prefix = usize::from(operands.declaration.enclosing_instance);
        let mut provided = operands.args.into_iter();
        let mut forwarded = Vec::with_capacity(operands.params.len());
        let mut slots = Vec::with_capacity(operands.params.len());
        for (ordinal, &param_ty) in operands.params.iter().enumerate() {
            let is_default = ordinal >= prefix
                && operands
                    .defaults
                    .contains(&u32::try_from(ordinal - prefix).expect("fits u32"));
            if is_default {
                slots.push(SuperForwardSlot::Omitted(param_ty));
            } else {
                let arg = provided.next().ok_or_else(|| {
                    mismatch("a superclass constructor delegation lost a provided argument")
                })?;
                let index = forwarded.len();
                forwarded.push((arg, param_ty));
                slots.push(SuperForwardSlot::Forwarded(index));
            }
        }
        if provided.next().is_some() {
            return Err(mismatch(
                "a superclass constructor delegation left an unmapped argument",
            ));
        }
        Ok(SuperclassForwards {
            operands: forwarded,
            slots,
            defaults: operands.defaults,
            // The superclass constructor's own declared frame, as a source class records it: a
            // backend couples it to the constructor's physical frame, while each operand above is
            // carried at its type in this object's instantiation.
            params: operands.declaration.declared_parameters().to_vec(),
            target: IrConstructorTarget {
                ordinal,
                access: crate::ir::IrConstructorAccess::Unrestricted,
            },
            external,
        })
    }

    fn captures_of(&self, class: &KlibIrClass) -> Lowered<Vec<Capture>> {
        let mut seen = HashSet::default();
        let mut captures = Vec::new();
        let mut add_captures =
            |(symbols, callees): (Vec<&KlibIrSymbol>, Vec<&KlibIrSymbol>)| -> Lowered<()> {
                for callee in callees {
                    // A constructor call forwards the captures required by the local class it
                    // builds.
                    if let Some(local) = self.local_classes.get(&callee.signature) {
                        for capture in &local.captures {
                            if seen.insert(capture.symbol.clone()) {
                                captures.push(capture.clone());
                            }
                        }
                    }
                    // A call of a local function passes the values it captures.
                    if let Some(local) = self.local_functions.get(&callee.signature) {
                        for symbol in local.captured_symbols() {
                            if seen.insert(symbol.clone()) {
                                captures.extend(self.capture(symbol)?);
                            }
                        }
                    }
                }
                for symbol in symbols {
                    if seen.insert(symbol.clone()) {
                        captures.extend(self.capture(symbol)?);
                    }
                }
                Ok(())
            };
        for member in &class.members {
            match member {
                KlibIrMember::Function(id) => {
                    add_captures(
                        self.arena
                            .lexical_references_in_body(self.arena.function(*id)),
                    )?;
                }
                KlibIrMember::Property(property) => {
                    if let Some(initializer) = property
                        .backing_field
                        .as_ref()
                        .and_then(|field| field.initializer)
                    {
                        add_captures(self.arena.lexical_references_in_expression(initializer))?;
                    }
                    for accessor in property.getter.iter().chain(&property.setter) {
                        add_captures(
                            self.arena
                                .lexical_references_in_body(self.arena.function(*accessor)),
                        )?;
                    }
                }
                KlibIrMember::Field(field) => {
                    if let Some(initializer) = field.initializer {
                        add_captures(self.arena.lexical_references_in_expression(initializer))?;
                    }
                }
                KlibIrMember::AnonymousInitializer { statements, .. } => {
                    add_captures(self.arena.lexical_references_in_statements(statements))?;
                }
                _ => {}
            }
        }
        Ok(captures)
    }

    fn capture(&self, symbol: &KlibIrSymbol) -> Lowered<Option<Capture>> {
        // A captured `var` the frame reaches through a shared cell stores that cell.
        if let Some(element) = self.cell_element(symbol) {
            let name = self
                .locals
                .name(symbol)
                .or_else(|| {
                    self.header
                        .parameter_identity(symbol)
                        .and_then(|(_, identity)| identity.source_name.clone())
                })
                .ok_or_else(|| mismatch("an object literal captures an unnamed `var`"))?;
            return Ok(Some(Capture {
                symbol: symbol.clone(),
                name,
                ty: element,
                crossinline: None,
                receiver: None,
                cell: true,
            }));
        }
        if let Some((slot, identity)) = self.header.parameter_identity(symbol) {
            // A receiver has no source name; its declaration fact names the capture, and a target
            // spells it.
            let receiver = match identity.source_name {
                Some(_) => None,
                None => self
                    .header
                    .capture_parameter(
                        symbol,
                        0,
                        crate::ir::IrCapturingCallable::LocalFunction,
                        &self
                            .ir
                            .facts(self.function.function)
                            .params
                            .as_ref()
                            .expect("a body publishes its parameters")
                            .captured_receivers,
                        false,
                    )?
                    .and_then(|parameter| parameter.receiver),
            };
            let name = match (&identity.source_name, &receiver) {
                (Some(name), _) => name.clone(),
                (None, Some(crate::ir::IrCapturedReceiver::Callable { label, .. })) => {
                    label.to_string()
                }
                (None, _) => {
                    return Err(mismatch("an object literal captures an unnamed parameter"))
                }
            };
            let crossinline = self.crossinline_parameter(slot);
            return Ok(Some(Capture {
                symbol: (*symbol).clone(),
                name,
                ty: self.header.slot_type(slot),
                crossinline,
                receiver,
                cell: false,
            }));
        }
        // The instance a member's body reads as `this` is no declared parameter, yet an object
        // literal written in the member reads it as the enclosing instance.
        if let Some(value) = self.header.value(symbol) {
            let receiver = self
                .header
                .capture_parameter(
                    symbol,
                    0,
                    crate::ir::IrCapturingCallable::LocalFunction,
                    &self
                        .ir
                        .facts(self.function.function)
                        .params
                        .as_ref()
                        .expect("a body publishes its parameters")
                        .captured_receivers,
                    false,
                )?
                .and_then(|parameter| parameter.receiver);
            if receiver.is_none() {
                return Err(mismatch("an object literal captures an unnamed receiver"));
            }
            return Ok(Some(Capture {
                symbol: (*symbol).clone(),
                name: "this$0".to_owned(),
                ty: self.header.slot_type(value.index),
                crossinline: None,
                receiver,
                cell: false,
            }));
        }
        // An inner class's member reads its outer class's `this` from a field; an object literal
        // in it captures that instance as the enclosing class's receiver, as a closure does.
        if let Some((ty, receiver)) = self.outer_instance_capture(symbol)? {
            return Ok(Some(Capture {
                symbol: symbol.clone(),
                name: super::super::body_unit::OUTER_INSTANCE_FIELD.to_owned(),
                ty,
                crossinline: None,
                receiver: Some(receiver),
                cell: false,
            }));
        }
        if let Some(local) = self.locals.get(symbol) {
            if local.mutable {
                return unsupported("an object literal capturing a mutable local");
            }
            return Ok(Some(Capture {
                symbol: (*symbol).clone(),
                name: self
                    .locals
                    .name(symbol)
                    .unwrap_or_else(|| "capture".to_owned()),
                ty: local.ty,
                crossinline: None,
                receiver: None,
                cell: false,
            }));
        }
        if let Some((name, initializer)) = self.compiler_alias(symbol) {
            // Inline argument aliases have no slot in this body. Give the object its own
            // capture field, initialized through the same alias an ordinary read resolves.
            return Ok(Some(Capture {
                symbol: symbol.clone(),
                name: name.to_owned(),
                ty: self.ty(self.arena.expr(initializer), "capture")?,
                crossinline: None,
                receiver: None,
                cell: false,
            }));
        }
        Ok(None)
    }

    fn crossinline_parameter(&self, slot: u32) -> Option<u32> {
        let info = self.ir.facts(self.function.function).params.as_ref()?;
        let offset = self.header.parameter_count() - self.header.params().len();
        let index = usize::try_from(slot).ok()?.checked_sub(offset)?;
        matches!(
            info.inline_modifiers.get(index).copied(),
            Some(crate::types::InlineParameterModifier::Crossinline)
        )
        .then_some(slot)
    }

    fn supertypes(&self, class: &KlibIrClass) -> Lowered<(TypeName, Vec<TypeName>, Vec<Ty>)> {
        let mut superclass = crate::types::wk::any();
        let mut interfaces = Vec::new();
        let mut supertypes = Vec::new();
        for supertype in &class.supertypes {
            // A function type supertype is the function classifier it is an instance of.
            let ty = crate::libraries::function_classifiers::supertype_classifier(
                self.semantic(*supertype)?,
            );
            let Some(name) = ty.non_null().kotlin_class_internal() else {
                return Err(mismatch(
                    "an object literal's supertype is not a classifier",
                ));
            };
            if name == crate::types::wk::any() {
                // The serialized root type is evidence for overrides of its members.
                supertypes.push(ty);
                continue;
            }
            if self.linker.is_interface(name)? {
                interfaces.push(name);
            } else if superclass == crate::types::wk::any() {
                superclass = name;
            } else {
                return unsupported("an object literal with two superclass types");
            }
            supertypes.push(ty);
        }
        Ok((superclass, interfaces, supertypes))
    }

    fn lower_members(
        &mut self,
        class: &KlibIrClass,
        class_id: ClassId,
        owner: TypeName,
        supertypes: &[Ty],
        captures: &HashMap<KlibIrSymbol, CaptureField>,
        storage: &ObjectStorage<'a>,
    ) -> Lowered<()> {
        // Every member is declared before any body is lowered, so a body calls the members the
        // object declares, its properties' accessors included, as it calls any function.
        let mut declared = HashMap::default();
        for member_kind in &class.members {
            let functions: Vec<_> = match member_kind {
                KlibIrMember::Function(id) if !self.arena.function(*id).constructor => vec![*id],
                KlibIrMember::Property(property) => property
                    .getter
                    .iter()
                    .chain(&property.setter)
                    .copied()
                    .collect(),
                _ => Vec::new(),
            };
            for id in functions {
                let function = self.arena.function(id);
                let mut member = self.declare_member(function, owner)?;
                if let KlibIrMember::Property(property) = member_kind {
                    if property.getter == Some(id) {
                        member.property = Some(property.name.as_str().into());
                    }
                }
                self.object_members
                    .insert(function.base.symbol.signature.clone(), member.clone());
                declared.insert(id, member);
            }
        }
        let serialized_supertypes = class
            .supertypes
            .iter()
            .filter_map(|&supertype| match self.arena.ty(supertype) {
                KlibIrType::Simple { classifier, .. } => match &classifier.signature {
                    KlibIrSignature::Public(public) => Some(public.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        let supertypes = ObjectSupertypes {
            applied: supertypes,
            declared: &serialized_supertypes,
        };
        for member in &class.members {
            match member {
                KlibIrMember::Function(id) if !self.arena.function(*id).constructor => {
                    let function = self.arena.function(*id).clone();
                    let (fun, ret, params) = self.lower_member(
                        &function,
                        &declared[id],
                        class_id,
                        owner,
                        captures,
                        storage,
                    )?;
                    self.ir.classes[class_id as usize].methods.push(fun);
                    self.record_function_override(
                        &function,
                        fun,
                        owner,
                        &supertypes,
                        &params,
                        ret,
                    )?;
                }
                KlibIrMember::Property(property) => {
                    let Some(getter_id) = property.getter else {
                        return unsupported("an object literal property without a getter");
                    };
                    let name = property.name.clone();
                    let getter = self.arena.function(getter_id).clone();
                    let (fun, ret, _) = self.lower_member(
                        &getter,
                        &declared[&getter_id],
                        class_id,
                        owner,
                        captures,
                        storage,
                    )?;
                    self.ir.classes[class_id as usize].methods.push(fun);
                    let setter = match property.setter {
                        Some(setter_id) => {
                            let setter = self.arena.function(setter_id).clone();
                            let (fun, _, _) = self.lower_member(
                                &setter,
                                &declared[&setter_id],
                                class_id,
                                owner,
                                captures,
                                storage,
                            )?;
                            self.ir.classes[class_id as usize].methods.push(fun);
                            Some((setter, fun))
                        }
                        None => None,
                    };
                    let property_ordinal =
                        self.ir.classes[class_id as usize].properties.len() as u32;
                    let dispatched = self.record_property_override(
                        &name,
                        (&getter, fun),
                        setter.as_ref().map(|(setter, fun)| (setter, *fun)),
                        (owner, property_ordinal),
                        &supertypes,
                        ret,
                    )?;
                    self.ir.classes[class_id as usize]
                        .properties
                        .push(property_declaration(
                            &name,
                            property.base.flags,
                            ret,
                            fun,
                            setter.map(|(_, fun)| fun),
                            dispatched,
                        )?);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn declare_member(
        &mut self,
        function: &KlibIrFunction,
        owner: TypeName,
    ) -> Lowered<ObjectMember> {
        let mut params = Vec::new();
        let mut identities = Vec::new();
        for parameter in &function.regular_parameters {
            let ty = self.semantic(parameter.ty)?;
            params.push(ty);
            identities.push(crate::fir::ResolvedParameterIdentity::Source(
                parameter.name.clone().into_boxed_str(),
            ));
        }
        let ret = self.semantic(function.return_type)?;
        let fun = self.ir.add_fun(IrFunction {
            name: function.name.clone(),
            params: params.clone(),
            ret,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: vec![None; params.len()],
        });
        if function.base.flags & crate::metadata::function_flags::IS_SUSPEND != 0 {
            self.ir.suspend_funs.push(fun);
        }
        self.ir.facts_mut(fun).source_name = Some(function.name.clone());
        self.ir.facts_mut(fun).params = Some(crate::ir::FnParamInfo::identities(
            identities
                .iter()
                .map(crate::ir::IrParameterIdentity::resolved)
                .collect(),
        ));
        Ok(ObjectMember {
            fun,
            owner,
            params,
            ret,
            property: None,
        })
    }

    fn lower_member(
        &mut self,
        function: &KlibIrFunction,
        declared: &ObjectMember,
        class: ClassId,
        owner: TypeName,
        captures: &HashMap<KlibIrSymbol, CaptureField>,
        storage: &ObjectStorage<'a>,
    ) -> Lowered<(FunId, Ty, Vec<Ty>)> {
        let (fun, ret, params) = (declared.fun, declared.ret, declared.params.clone());
        let statements = match &function.body {
            Some(crate::metadata::klib_ir::tree::KlibIrBody::Block(statements)) => statements,
            Some(_) => return Err(KlibBodyDeclineReason::SyntheticBody),
            None => return Err(KlibBodyDeclineReason::NoBody),
        };
        let frame = self.enter_member(function, class, owner, captures, storage, ret)?;
        let lowered = self.block(statements);
        self.exit_member(frame);
        let source = lowered?;
        let body = self.ir.add_expr(IrExpr::Block {
            stmts: vec![source],
            value: None,
        });
        self.ir.callable_scopes.insert(source);
        self.ir.callable_scopes.insert(body);
        self.ir.functions[fun as usize].body = Some(body);
        Ok((fun, ret, params))
    }

    fn enter_member(
        &mut self,
        function: &KlibIrFunction,
        class: ClassId,
        owner: TypeName,
        captures: &HashMap<KlibIrSymbol, CaptureField>,
        storage: &ObjectStorage<'a>,
        ret: Ty,
    ) -> Lowered<MemberFrame<'a>> {
        let mut locals = super::super::local_values::LocalValues::after(0);
        if let Some(receiver) = &function.dispatch_receiver {
            locals.temporary(&receiver.base.symbol, Ty::obj_name(owner), false)?;
        } else {
            locals.anonymous_slot();
        }
        for parameter in &function.regular_parameters {
            let ty = self.semantic(parameter.ty)?;
            locals.temporary(&parameter.base.symbol, ty, false)?;
        }
        let fields = super::instance_storage::InstanceStorageFrame::object_member(
            class,
            storage.declaring,
            storage.first_index,
            storage.fields.iter().copied(),
            storage.properties.clone(),
            Ty::obj_name(owner),
        );
        Ok(MemberFrame {
            instance_storage: self.instance_storage.replace(fields),
            locals: std::mem::replace(&mut self.locals, locals),
            captures: std::mem::replace(&mut self.captures, captures.clone()),
            member_return: self.member_return.replace(function.base.symbol.clone()),
            member_result: self.member_result.replace(ret),
            compiler_aliases: std::mem::take(&mut self.compiler_aliases),
            returnable_targets: std::mem::take(&mut self.returnable_targets),
            returnable_frames: std::mem::take(&mut self.returnable_frames),
            null_proven: std::mem::take(&mut self.null_proven),
            nested_reads: std::mem::take(&mut self.nested_reads),
            frame_values_recorded: std::mem::take(&mut self.frame_values_recorded),
        })
    }

    /// The constructor frame an object's field initializers run in: the object is value 0 and the
    /// captured values are its fields.
    fn enter_initializer(
        &mut self,
        class: &KlibIrClass,
        class_id: ClassId,
        owner: TypeName,
        captures: &HashMap<KlibIrSymbol, CaptureField>,
        storage: &ObjectStorage<'a>,
    ) -> Lowered<MemberFrame<'a>> {
        let mut locals = super::super::local_values::LocalValues::after(0);
        // An initializer reads the object itself, and the properties it stores, through the
        // class's own receiver, as a member does through its dispatch receiver.
        match &class.this_receiver {
            Some(receiver) => {
                locals.temporary(&receiver.base.symbol, Ty::obj_name(owner), false)?;
            }
            None => {
                locals.anonymous_slot();
            }
        }
        // The captured values and superclass operands take the constructor's first slots, and its
        // value parameters the slots after them.
        for _ in 0..storage.prefix_count {
            locals.anonymous_slot();
        }
        for (symbol, ty) in &storage.constructor_parameters {
            locals.temporary(symbol, *ty, false)?;
        }
        let fields = super::instance_storage::InstanceStorageFrame::object_initializer(
            class_id,
            storage.declaring,
            storage.first_index,
            storage.fields.iter().copied(),
            storage.properties.clone(),
            Ty::obj_name(owner),
        );
        Ok(MemberFrame {
            instance_storage: self.instance_storage.replace(fields),
            locals: std::mem::replace(&mut self.locals, locals),
            captures: std::mem::replace(&mut self.captures, captures.clone()),
            member_return: self.member_return.take(),
            member_result: self.member_result.take(),
            compiler_aliases: std::mem::take(&mut self.compiler_aliases),
            returnable_targets: std::mem::take(&mut self.returnable_targets),
            returnable_frames: std::mem::take(&mut self.returnable_frames),
            null_proven: std::mem::take(&mut self.null_proven),
            nested_reads: std::mem::take(&mut self.nested_reads),
            frame_values_recorded: std::mem::take(&mut self.frame_values_recorded),
        })
    }

    /// Runs the object's property initializers and `init` blocks in declaration order: each
    /// property with storage's initializer is stored into its field.
    fn initialize_object(
        &mut self,
        class: &'a KlibIrClass,
        class_id: ClassId,
        owner: TypeName,
        captures: &HashMap<KlibIrSymbol, CaptureField>,
        storage: &ObjectStorage<'a>,
        stored: &[(&KlibIrField, Ty, u32, bool)],
    ) -> Lowered<()> {
        let runs_blocks = class
            .members
            .iter()
            .any(|member| matches!(member, KlibIrMember::AnonymousInitializer { .. }));
        if !runs_blocks && stored.iter().all(|(field, ..)| field.initializer.is_none()) {
            return Ok(());
        }
        let frame = self.enter_initializer(class, class_id, owner, captures, storage)?;
        let lowered = self.object_initializers(class, class_id, owner, stored);
        self.exit_member(frame);
        let body = self.ir.add_expr(IrExpr::Block {
            stmts: lowered?,
            value: None,
        });
        self.ir.callable_scopes.insert(body);
        self.ir.classes[class_id as usize].init_body = Some(body);
        Ok(())
    }

    fn object_initializers(
        &mut self,
        class: &'a KlibIrClass,
        class_id: ClassId,
        owner: TypeName,
        stored: &[(&KlibIrField, Ty, u32, bool)],
    ) -> Lowered<Vec<ExprId>> {
        // The steps are the class's own: `record_initializer` orders them by member and refuses a
        // flagged (static) initializer exactly as it does for an ordinary class.
        let mut steps = Vec::new();
        for member in &class.members {
            let field = match member {
                KlibIrMember::Property(property) => property.backing_field.as_ref(),
                KlibIrMember::Field(field) => Some(field),
                _ => None,
            }
            .map(|field| {
                stored
                    .iter()
                    .position(|(stored, ..)| stored.base.symbol == field.base.symbol)
                    .map(|position| (position as u32, field))
                    .ok_or_else(|| mismatch("an object literal field has no storage"))
            })
            .transpose()?;
            record_initializer(member, field, &mut steps)?;
        }
        self.initialization_statements(&steps, |lowering, position, initializer| {
            let (_, ty, index, _) = stored[position as usize];
            let value = lowering.operand(initializer, ty)?;
            let receiver = lowering.ir.add_expr(IrExpr::GetValue(0));
            lowering.ir.set_logical_type(receiver, Ty::obj_name(owner));
            let store = lowering.ir.add_expr(IrExpr::SetField {
                receiver,
                class: class_id,
                index,
                value,
            });
            Ok(lowering.typed(store, Ty::Unit))
        })
    }

    fn exit_member(&mut self, frame: MemberFrame<'a>) {
        self.instance_storage = frame.instance_storage;
        self.locals = frame.locals;
        self.captures = frame.captures;
        self.member_return = frame.member_return;
        self.member_result = frame.member_result;
        self.compiler_aliases = frame.compiler_aliases;
        self.returnable_targets = frame.returnable_targets;
        self.returnable_frames = frame.returnable_frames;
        self.null_proven = frame.null_proven;
        self.nested_reads = frame.nested_reads;
        self.frame_values_recorded = frame.frame_values_recorded;
    }

    /// The declarations of the object's supertypes that `function` overrides as an accessor of
    /// role `accessor`, or as a function when it is `None`. Each declaration is one record.
    fn declared_overrides(
        &self,
        function: &KlibIrFunction,
        supertypes: &ObjectSupertypes,
        accessor: Option<KlibAccessorRole>,
    ) -> Lowered<Vec<MemberOverride>> {
        let mut records: Vec<MemberOverride> = Vec::new();
        for symbol in &function.overridden {
            for record in self.linker.dependency_overrides(
                symbol,
                supertypes.applied,
                supertypes.declared,
                accessor,
            )? {
                if !records
                    .iter()
                    .any(|known| known.identity == record.identity)
                {
                    records.push(record);
                }
            }
        }
        Ok(records)
    }

    fn record_function_override(
        &mut self,
        function: &KlibIrFunction,
        fun: FunId,
        owner: TypeName,
        supertypes: &ObjectSupertypes,
        params: &[Ty],
        ret: Ty,
    ) -> Lowered<()> {
        use crate::fir::ResolvedFunctionOverrideTarget;
        let records = self.declared_overrides(function, supertypes, None)?;
        let suspend = self.ir.suspend_funs.contains(&fun);
        for symbol in &function.overridden {
            self.linker.publish_function_type_invoke(
                self.ir,
                symbol,
                InvokeImplementation {
                    implementation: None,
                    function: Some(fun),
                    owner,
                    name: &function.name,
                    parameters: params,
                    parameter_identities: &[],
                    result: ret,
                    suspend,
                },
            )?;
        }
        for record in records {
            if record.suspend != suspend {
                return Err(mismatch(
                    "an override's suspend modifier differs from its member declaration",
                ));
            }
            let target = ResolvedFunctionOverrideTarget::External(
                self.linker.external_override(&record.identity)?,
            );
            let interface = self.linker.is_interface(record.owner)?;
            self.ir
                .function_overrides
                .entry(owner)
                .or_default()
                .push(IrFunctionOverride {
                    implementation: target,
                    implementation_function: Some(fun),
                    implementation_owner: owner,
                    overridden: target,
                    overridden_owner: record.owner,
                    overridden_semantic_role: None,
                    collection_barrier: None,
                    overridden_is_interface: interface,
                    name: function.name.clone(),
                    declared_parameters: record.declared_parameters,
                    declared_result: record.declared_result,
                    applied_parameters: record.applied_parameters,
                    applied_result: record.applied_result,
                    implementation_parameters: params.to_vec(),
                    implementation_parameter_identities: Vec::new(),
                    overridden_parameter_identities: record.declared_parameter_identities,
                    implementation_result: ret,
                    suspend,
                    has_kotlin_superclass_override: false,
                    depth: 1,
                });
        }
        Ok(())
    }

    /// An override of the accessor `record` names, which this unit emits as a method of the
    /// class it materializes: the override edge of a function that takes `params` and returns
    /// `ret`.
    fn record_accessor_method_override(
        &mut self,
        (accessor, fun): (&KlibIrFunction, FunId),
        owner: TypeName,
        record: MemberOverride,
        interface: bool,
        (params, ret): (Vec<Ty>, Ty),
    ) -> Lowered<()> {
        if record.suspend || self.ir.suspend_funs.contains(&fun) {
            return Err(mismatch("a property accessor override is suspend"));
        }
        let target = crate::fir::ResolvedFunctionOverrideTarget::External(
            self.linker.external_override(&record.identity)?,
        );
        self.ir
            .function_overrides
            .entry(owner)
            .or_default()
            .push(IrFunctionOverride {
                implementation: target,
                implementation_function: Some(fun),
                implementation_owner: owner,
                overridden: target,
                overridden_owner: record.owner,
                overridden_semantic_role: record.semantic_role,
                collection_barrier: None,
                overridden_is_interface: interface,
                name: accessor.name.clone(),
                declared_parameters: record.declared_parameters,
                declared_result: record.declared_result,
                applied_parameters: record.applied_parameters,
                applied_result: record.applied_result,
                implementation_parameters: params,
                implementation_parameter_identities: Vec::new(),
                overridden_parameter_identities: record.declared_parameter_identities,
                implementation_result: ret,
                suspend: false,
                has_kotlin_superclass_override: false,
                depth: 1,
            });
        Ok(())
    }

    fn record_property_override(
        &mut self,
        name: &str,
        (getter, fun): (&KlibIrFunction, FunId),
        setter: Option<(&KlibIrFunction, FunId)>,
        (owner, property): (TypeName, u32),
        supertypes: &ObjectSupertypes,
        ty: Ty,
    ) -> Lowered<bool> {
        use crate::fir::ResolvedPropertyOverrideTarget;
        let mut dispatched = false;
        // The getter is the implementation of every edge it overrides; each declaration a fake
        // override stands for is one edge.
        let records =
            self.declared_overrides(getter, supertypes, Some(KlibAccessorRole::Getter))?;
        let mut setter_records = match setter {
            Some((setter, _)) => {
                self.declared_overrides(setter, supertypes, Some(KlibAccessorRole::Setter))?
            }
            None => Vec::new(),
        };
        for record in records {
            // The same property's setter is the implementation of the edge's setter.
            let written = setter_records
                .iter()
                .position(|written| accesses_same_property(&written.identity, &record.identity))
                .map(|index| setter_records.swap_remove(index));
            let setter = setter.zip(written);
            let external = self.linker.external_override(&record.identity)?;
            let interface = self.linker.is_interface(record.owner)?;
            // An accessor a class this unit materializes declares is a method of that class,
            // whose slot a function override edge reaches.
            if self.ir.dependency_methods.contains_key(&external) {
                if let Some((setter, written)) = setter {
                    let signature = (vec![ty], Ty::Unit);
                    self.record_accessor_method_override(
                        setter, owner, written, interface, signature,
                    )?;
                }
                let signature = (Vec::new(), ty);
                self.record_accessor_method_override(
                    (getter, fun),
                    owner,
                    record,
                    interface,
                    signature,
                )?;
                continue;
            }
            let target = ResolvedPropertyOverrideTarget::External(external);
            self.ir
                .property_overrides
                .entry(owner)
                .or_default()
                .push(IrPropertyOverride {
                    implementation: crate::ir::IrPropertyImplementation::Lexical {
                        owner,
                        property,
                    },
                    implementation_getter: Some(fun),
                    implementation_setter: setter.as_ref().map(|((_, fun), _)| *fun),
                    implementation_owner: owner,
                    overridden: target,
                    overridden_owner: record.owner,
                    overridden_is_interface: interface,
                    name: name.to_owned(),
                    declared_type: record.declared_result,
                    applied_type: record.applied_result,
                    implementation_type: ty,
                    declared_receiver: None,
                    implementation_receiver: None,
                    declared_contexts: Vec::new(),
                    implementation_contexts: Vec::new(),
                    declared_context_identities: Vec::new(),
                    overridden_setter_value: setter
                        .as_ref()
                        .map(|_| crate::fir::ResolvedParameterIdentity::setter_value(None)),
                    implementation_mutable: setter.is_some(),
                    has_kotlin_superclass_override: false,
                    depth: 1,
                });
            dispatched = true;
        }
        Ok(dispatched)
    }
}

/// Whether `setter` and `getter` identify accessors of one property.
fn accesses_same_property(
    setter: &KlibDependencyCallable,
    getter: &KlibDependencyCallable,
) -> bool {
    use crate::metadata::id_signature::KlibDeclarationSignature::Accessor;
    match (&setter.declaration, &getter.declaration) {
        (Accessor(written), Accessor(read)) => {
            setter.module == getter.module && written.property() == read.property()
        }
        _ => false,
    }
}

/// The supertypes of an object literal's class, as its members override through them.
struct ObjectSupertypes<'a> {
    /// The supertypes as the checker applies them.
    applied: &'a [Ty],
    /// The supertypes as the KLIB serialized them, by their public signatures.
    declared: &'a [KlibPublicIdSignature],
}

struct MemberFrame<'a> {
    instance_storage: Option<super::instance_storage::InstanceStorageFrame<'a>>,
    locals: super::super::local_values::LocalValues,
    captures: HashMap<KlibIrSymbol, CaptureField>,
    member_return: Option<KlibIrSymbol>,
    member_result: Option<Ty>,
    compiler_aliases: HashMap<KlibIrSymbol, crate::metadata::klib_ir::tree::KlibIrVariableId>,
    returnable_targets: Vec<KlibIrSymbol>,
    returnable_frames: Vec<super::compiler_blocks::ReturnableFrame>,
    null_proven: HashSet<super::safe_calls::NullProvenRead>,
    nested_reads: HashSet<&'a KlibIrSymbol>,
    frame_values_recorded: bool,
}

/// An object literal property, with the modality its serialized declaration flags state: only an
/// `open` or `abstract` one (an `override` not marked `final` included) dispatches, and only when it
/// overrides a property of a supertype the unit does not materialize; an accessor of a class the
/// unit materializes is overridden as that class's method, so the property itself stays final.
/// Whether `field` is the field of an interface delegation.
fn is_delegate_field(field: &KlibIrField) -> bool {
    field.base.origin == "DELEGATE"
}

fn property_declaration(
    name: &str,
    flags: u64,
    ty: Ty,
    getter: FunId,
    setter: Option<FunId>,
    dispatched: bool,
) -> Lowered<IrProperty> {
    use crate::metadata::semantic::KotlinModality;
    let modality = match crate::metadata::semantic::declaration_modality(flags) {
        KotlinModality::Sealed => return Err(mismatch("an object literal property is sealed")),
        _ if !dispatched => crate::ir::IrPropertyModality::Final,
        KotlinModality::Final => crate::ir::IrPropertyModality::Final,
        KotlinModality::Open => crate::ir::IrPropertyModality::Open,
        KotlinModality::Abstract => crate::ir::IrPropertyModality::Abstract,
    };
    let modifiers = crate::ir::IrPropertyModifiers {
        modality,
        declared_getter: true,
        ..crate::ir::IrPropertyModifiers::default()
    };
    Ok(IrProperty {
        name: name.to_owned(),
        origin: crate::ir::IrPropertyOrigin::Declaration,
        declaration_span: None,
        diagnostic_span: None,
        getter_diagnostic_span: None,
        setter_diagnostic_span: None,
        context_params: Vec::new(),
        source_order: u32::MAX,
        decl_line: 0,
        accessor_lines: crate::ir::IrAccessorLines::default(),
        ty,
        type_params: Vec::new(),
        visibility: crate::types::Visibility::Public,
        return_value_status: Default::default(),
        annotations: Box::new([]),
        initializer: None,
        storage_ty: None,
        backing_field: None,
        is_var: setter.is_some(),
        is_open: modality != crate::ir::IrPropertyModality::Final,
        // An object literal's class is never a value class.
        dispatched: modifiers.dispatches(false, crate::types::Visibility::Public),
        modifiers,
        delegate_field: None,
        has_constant_initializer: false,
        is_private: false,
        setter_visibility: crate::types::Visibility::Public,
        getter: Some(getter),
        setter,
        needs_access_bridge: false,
        accessor_annotations: Default::default(),
    })
}
