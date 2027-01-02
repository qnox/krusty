//! Objects: construction, fields, dispatch, `is`/`as`, and the functions every class needs
//! beyond its methods — its constructors, the accessors its table synthesizes, and an `object`'s
//! lazily built instance.
//!
//! A value of a class type is carried as `(ref null eq)` (see `super::super::super::objects`), so
//! reading a field or a dispatch table first casts it: to the class's struct for a field, to
//! `$Object` for its table. The frontend proved the value is of the class; the cast is what tells
//! the validator.

use krusty::backend::class_tables::module_slots::PlanKey;
use krusty::backend::class_tables::{
    function_key, member_property_access, AccessorRole, AnyMember, MemberPropertyAccess, SlotKey,
};
use krusty::backend::interface_identity::member_identity;
use krusty::fir::{
    CallableId, ExternalCallableId, PropertyId, ResolvedFunctionOverrideTarget,
    ResolvedPropertyOverrideTarget,
};
use krusty::ir::{
    Callee, ClassId, CtorDelegateTarget, FunId, IrExpr, IrFile, IrLocalPropertyLayout,
    IrSuperCallKind, IrTypeOp, IrVirtualTarget,
};
use krusty::kotlin_version::{KotlincPlatform, Quirk};
use krusty::types::{Ty, TyKind, TypeName};

use super::super::super::encode::{
    BlockType, Code, Function, HeapType, Module, StorageType, ValType,
};
use super::super::super::interface_dispatch::MemberRef;
use super::super::super::objects::{slot_field, REFERENCE};
use super::super::super::runtime::{Runtime, EQZ32, OR32};
use super::super::classes::{Accessor, FileClasses};
use super::super::interface_members::{member_signature, operand_accessor_types};
use super::super::property_registry::{
    AccessorProperty, MemberProperty, MemberPropertyDefinition, TopLevelProperty,
};
use super::{carrier, Body, FileContext, Unsupported, STRING};

/// The heap type of the runtime's `String`, type 1 (see `STRING`).
pub(super) const STRING_HEAP: HeapType = HeapType::Concrete(1);

mod annotation_members;
mod override_bridges;
mod root_any;
mod super_access;
mod unrealized_members;

pub(super) use unrealized_members::UnprintedValues;

#[cfg(test)]
mod tests;

impl Body<'_> {
    pub(super) fn file_classes(&self) -> Result<&FileClasses, Unsupported> {
        self.classes
            .ok_or_else(|| "an object of a class declared in another file".to_string())
    }

    /// The class of this file a type names, if it names one.
    pub(super) fn class_of_type(&self, ty: Ty) -> Option<ClassId> {
        self.classes?;
        match ty.non_null().kind() {
            TyKind::Obj(name, _) => self.ir.class_id_by_name(name),
            _ => None,
        }
    }

    /// The type `class`'s instances have.
    fn object_type(&self, class: ClassId) -> Ty {
        Ty::obj_name(self.ir.classes[class as usize].fq_name)
    }

    /// Push `id`, a value of a class type, as `class`'s struct.
    fn object(&mut self, id: u32, class: ClassId) -> Result<u32, Unsupported> {
        let structure = self.file_classes()?.structure(class);
        self.value(id, self.object_type(class))?;
        self.code.ref_cast(false, HeapType::Concrete(structure));
        Ok(structure)
    }

    pub(super) fn field_read(
        &mut self,
        receiver: u32,
        class: ClassId,
        index: u32,
    ) -> Result<(), Unsupported> {
        if let Some(read) = self.materialized_value_storage_read(receiver, class, index) {
            return read;
        }
        let structure = self.object(receiver, class)?;
        let field = self.file_classes()?.field(class, index);
        self.code.struct_get(structure, field);
        Ok(())
    }

    /// A field read with the throw-if-null a `lateinit` field carries. Every read of a `lateinit`
    /// field is guarded, the default getter's included; only the raw read `isInitialized` makes
    /// (`LateinitInitialized`) uses [`Self::field_read`] alone.
    pub(super) fn guarded_field_read(
        &mut self,
        receiver: u32,
        class: ClassId,
        index: u32,
    ) -> Result<(), Unsupported> {
        self.field_read(receiver, class, index)?;
        let field = &self.ir.classes[class as usize].fields[index as usize];
        if !field.is_lateinit() {
            return Ok(());
        }
        let name = field.name.clone();
        let reference @ ValType::Ref { .. } =
            super::super::classes::field_carrier(self.module, self.ir, class, index)?
        else {
            return Err("a `lateinit` read without a reference carrier".to_string());
        };
        self.guard_lateinit(reference, &name)
    }

    /// Consume one checked enclosing edge through the producer-certified constructor field.
    /// The existing field reader evaluates the receiver exactly once and projects its GC layout.
    pub(super) fn enclosing_instance(
        &mut self,
        receiver: u32,
        inner: TypeName,
        outer: TypeName,
    ) -> Result<(), Unsupported> {
        let (class, field) = super::super::classes::enclosing_field(self.ir, inner, outer)
            .ok_or_else(|| "an enclosing instance without authenticated storage".to_string())?;
        self.field_read(receiver, class, field)
    }

    /// Whether `id` is a declaration's own initializer store of the value its freshly allocated
    /// field already holds ([`krusty::ir::IrFile::holds_fresh_value`]), which kotlinc omits from
    /// 2.5 ([`krusty::kotlin_version::Quirk::WasmKeepsDefaultFieldInitializers`]). Allocation fills
    /// every field with its default, so the store changes nothing but a value a superclass
    /// constructor wrote through an override first.
    pub(super) fn is_elided_initializer_store(&mut self, id: u32) -> Result<bool, Unsupported> {
        if self
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::WasmKeepsDefaultFieldInitializers)
            || !self.ir.property_initializer_stores.contains(&id)
        {
            return Ok(false);
        }
        let IrExpr::SetField {
            class,
            index,
            value,
            ..
        } = self.ir.expr(id)
        else {
            return Ok(false);
        };
        let (class, index, value) = (*class, *index, *value);
        let carrier = super::super::classes::field_carrier(self.module, self.ir, class, index)?;
        Ok(self
            .ir
            .holds_fresh_value(!matches!(carrier, ValType::Ref { .. }), value))
    }

    pub(super) fn field_write(
        &mut self,
        receiver: u32,
        class: ClassId,
        index: u32,
        value: u32,
    ) -> Result<(), Unsupported> {
        let structure = self.object(receiver, class)?;
        // A shared-capture field stores the holder, never the element it holds.
        match self
            .ir
            .shared_class_capture_fields
            .get(&(class, index))
            .copied()
        {
            Some(element) => self.shared_field_value(value, element)?,
            None => {
                let ty = self.ir.classes[class as usize].fields[index as usize].ty;
                self.argument(value, ty)?;
            }
        }
        let field = self.file_classes()?.field(class, index);
        self.code.struct_set(structure, field);
        Ok(())
    }

    /// `C(args)`: initialize `C`, then a new instance, then the constructor the construction
    /// at `site` selects. Initialization is the `new` that precedes argument generation:
    /// each superclass, then `C`.
    pub(super) fn construction(
        &mut self,
        site: u32,
        internal: krusty::types::TypeName,
        args: &[u32],
        selected: Option<&[Ty]>,
    ) -> Result<(), Unsupported> {
        if let Some(constructed) = self.scalar_value_construction(internal, args, selected) {
            return constructed;
        }
        if let Some(constructed) = self.array_storage_construction(internal, args) {
            return constructed;
        }
        let Some(class) = self.classes.and(self.ir.class_id_by_name(internal)) else {
            if let Some(constructed) = self.cross_file_construction(site, internal, args) {
                return constructed;
            }
            // Boundary conversion for a diagnostic.
            return Err(format!(
                "construction of the library class `{}`",
                internal.render().replace('/', ".")
            ));
        };
        let declaration = &self.ir.classes[class as usize];
        let name = declaration.fq_name();
        if declaration.is_interface || declaration.is_abstract || declaration.is_sealed {
            return Err(format!("construction of the abstract class `{name}`"));
        }
        if declaration.is_object || declaration.is_companion {
            return Err(format!("construction of the object declaration `{name}`"));
        }
        let ordinal = krusty::backend::selected_constructor(self.ir, site, class, selected)
            .ok_or_else(|| format!("a call to an unknown constructor of `{name}`"))?;
        let form = &self.file_classes()?.forms[class as usize];
        let (constructor, params) = match ordinal.checked_sub(1) {
            None => (
                form.constructor,
                declaration.ctor_args.iter().map(|arg| arg.ty).collect(),
            ),
            Some(index) => {
                let secondary = &declaration.secondary_ctors[index as usize];
                let mut params = secondary.prefix_params.clone();
                params.extend(secondary.params.iter().copied());
                (Some(form.secondaries[index as usize]), params)
            }
        };
        let constructor =
            constructor.ok_or_else(|| format!("a primary constructor `{name}` lacks"))?;
        if params.len() != args.len() {
            return Err(format!(
                "a constructor call with omitted arguments (`{name}`)"
            ));
        }
        // What the construction initializes before the arguments. The operand stack is empty
        // here; allocation leaves the instance on it, and the companion getter cannot run on top
        // of that value.
        self.activate_class(class, |triggers| &triggers.before_arguments)?;
        let object = self.local(REFERENCE);
        self.allocate(class)?;
        self.code.local_tee(object);
        for (index, (arg, param)) in args.iter().zip(params).enumerate() {
            if let Some(element) = self.ir.constructor_shared_cell_element(class, index) {
                self.pass_shared_capture(*arg, element)?;
            } else {
                self.argument(*arg, param)?;
            }
        }
        self.code.call(constructor).local_get(object);
        Ok(())
    }

    /// `C(args)` of a class another file of the module declares: a call of the entry that file
    /// realizes for the constructor the checker selected, which allocates and initializes the
    /// instance. `None` when `internal` has no such constructor, so the library-class decline
    /// applies.
    fn cross_file_construction(
        &mut self,
        site: u32,
        internal: krusty::types::TypeName,
        args: &[u32],
    ) -> Option<Result<(), Unsupported>> {
        let constructor = *self.ir.module_constructions.selected.get(&site)?;
        let function = self.calls.instance(
            &krusty::backend::instance_links::InstanceEntry::Constructor {
                module: self.program_module_name.into(),
                declaration: constructor,
            },
        )?;
        // What the entry takes: an inner class's enclosing instance, then the declared parameters.
        let record = self.ir.module_constructions.records.get(&constructor)?;
        let parameters: Vec<Ty> = record
            .outer
            .map(Ty::obj_name)
            .into_iter()
            .chain(record.parameters.iter().copied())
            .collect();
        Some((|| {
            if parameters.len() != args.len() {
                // Boundary conversion for a diagnostic.
                return Err(format!(
                    "a constructor call with omitted arguments (`{}`)",
                    internal.render().replace('/', ".")
                ));
            }
            for (argument, parameter) in args.iter().zip(parameters.iter()) {
                self.argument(*argument, *parameter)?;
            }
            self.code.call(function);
            Ok(())
        })())
    }

    /// Push a new instance of `class`: its identity hash, and every field at its default value.
    fn allocate(&mut self, class: ClassId) -> Result<(), Unsupported> {
        let classes = self
            .classes
            .ok_or_else(|| "an object of a class declared in another file".to_string())?;
        let form = &classes.forms[class as usize];
        let table = form
            .table
            .ok_or("an instance of a class with no dispatch table")?;
        let structure = classes.structure(class);
        let mut chain = vec![class];
        while let Some(parent) = classes
            .tables
            .table(*chain.last().expect("non-empty"))
            .superclass
        {
            chain.push(parent);
        }
        let exception_rooted = classes.exception_base(class).is_some();
        self.code
            .global_get(table)
            .call(self.runtime.identity.allocate);
        match classes.laid_out_superclass(class) {
            Some(superclass) => {
                for field in &superclass.fields {
                    let StorageType::Val(value) = field.storage else {
                        return Err("a packed field of a superclass of another file".to_string());
                    };
                    default_value(&mut self.code, value);
                }
            }
            None => {
                self.enum_base_fields(class)?;
                if exception_rooted {
                    crate::exception_transport::ExceptionTransport::push_base_fields(
                        &mut self.code,
                        self.runtime.string,
                        None,
                        None,
                        None,
                    );
                }
            }
        }
        for &owner in chain.iter().rev() {
            let count = self.ir.classes[owner as usize].fields.len();
            for index in 0..count {
                let value = super::super::classes::field_carrier(
                    self.module,
                    self.ir,
                    owner,
                    u32::try_from(index).expect("too many fields"),
                )?;
                default_value(&mut self.code, value);
            }
        }
        self.code.struct_new(structure);
        Ok(())
    }

    /// The instance of an `object` declaration, built on first use.
    pub(super) fn singleton(
        &mut self,
        classifier: krusty::types::TypeName,
    ) -> Result<(), Unsupported> {
        if classifier == krusty::types::wk::unit() {
            let instance = self.runtime.unit_object(self.module);
            self.code.global_get(instance);
            return Ok(());
        }
        let getter = self.singleton_getter(classifier)?;
        self.code.call(getter);
        Ok(())
    }

    /// The function answering the instance of the `object` declaration `classifier`: its own
    /// getter when this file declares it, the entry another file realizes otherwise.
    pub(super) fn singleton_getter(
        &self,
        classifier: krusty::types::TypeName,
    ) -> Result<u32, Unsupported> {
        if self.ir.class_id_by_name(classifier).is_none() {
            if let Some(entry) =
                self.calls
                    .instance(&krusty::backend::instance_links::InstanceEntry::Object(
                        classifier,
                    ))
            {
                return Ok(entry);
            }
        }
        self.classes
            .and(self.ir.class_id_by_name(classifier))
            .and_then(|class| self.classes?.forms[class as usize].singleton)
            .map(|singleton| singleton.getter)
            .ok_or_else(|| {
                // Boundary conversion for a diagnostic.
                format!(
                    "the library object `{}`",
                    classifier.render().replace('/', ".")
                )
            })
    }

    /// `receiver.f(args)` through the slot of `class`'s method `index`.
    pub(super) fn method_call(
        &mut self,
        class: ClassId,
        index: u32,
        receiver: u32,
        args: &[Option<u32>],
    ) -> Result<(), Unsupported> {
        let function = self.ir.classes[class as usize].methods[index as usize];
        let Some(args) = args.iter().copied().collect::<Option<Vec<u32>>>() else {
            return Err(format!(
                "a call to `{}` with omitted arguments",
                self.ir.functions[function as usize].name
            ));
        };
        self.dispatch_function(class, function, receiver, &args)
    }

    fn dispatch_function(
        &mut self,
        class: ClassId,
        function: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        // A value class is final and none of its members can be overridden, and the receiver
        // need not be its box: a target-carried one (`UIntArray`) is the target's own value.
        // Its members are called directly, never through a table.
        if self.ir.classes[class as usize].is_value {
            return self.direct_method_call(class, function, receiver, args);
        }
        // No class extends a final one, so its member with a body is the function that runs.
        // The table read it replaces trapped on a null receiver, and so does this call.
        if self.ir.is_final_class_member(class, function) {
            return self.final_class_member_call(class, function, receiver, args);
        }
        let tables = &self.file_classes()?.tables;
        // A private interface member reaches no implementor's table: it is the member itself
        // that runs.
        if tables.table(class).direct_methods.contains(&function)
            || (self.ir.classes[class as usize].is_interface
                && self.ir.method_visibility(function) == krusty::types::Visibility::Private)
        {
            return self.direct_method_call(class, function, receiver, args);
        }
        let key = function_key(self.ir, class, function);
        let slot = tables.slot(class, &key);
        if slot.is_none() && self.ir.classes[class as usize].is_interface {
            let call = self
                .ir
                .checked_callable_functions
                .iter()
                .filter(|(_, candidate)| **candidate == function)
                .map(|(callable, _)| *callable)
                .min()
                .map(|callable| self.interface_function(callable))
                .transpose()?
                .flatten()
                .ok_or_else(|| {
                    format!(
                        "an interface member with no module-wide number (`{}`)",
                        self.ir.functions[function as usize].name
                    )
                })?;
            return self.interface_call(call, receiver, args);
        }
        let slot = slot.ok_or_else(|| {
            format!(
                "a method with no dispatch slot (`{}`)",
                self.ir.functions[function as usize].name
            )
        })?;
        let params = self.ir.functions[function as usize].params.clone();
        if params.len() != args.len() {
            return Err("a call whose arguments do not match its parameters".into());
        }
        self.dispatch(class, slot, receiver, args, &params, Some(function))
    }

    /// Call a method its class's table does not dispatch: a member of a dependency class that no
    /// subclass can override, such as its constructor initializer or a final member.
    fn direct_method_call(
        &mut self,
        class: ClassId,
        function: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        if self.ir.functions[function as usize].params.len() != args.len() {
            return Err("a call whose arguments do not match its parameters".into());
        }
        self.value(receiver, self.object_type(class))?;
        for (parameter, &arg) in args.iter().enumerate() {
            self.function_argument(function, parameter as u32, arg)?;
        }
        let function = self.emitted_function(function)?;
        self.code.call(function);
        Ok(())
    }

    /// `receiver.function(args)` where `function` is the only implementation the call can reach.
    /// The receiver is checked for null after the arguments are evaluated, where the table read
    /// of a dispatched call checks it.
    fn final_class_member_call(
        &mut self,
        class: ClassId,
        function: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        if self.ir.functions[function as usize].params.len() != args.len() {
            return Err("a call whose arguments do not match its parameters".into());
        }
        let this = self.local(REFERENCE);
        self.value(receiver, self.object_type(class))?;
        self.code.local_tee(this);
        for (parameter, &arg) in args.iter().enumerate() {
            self.function_argument(function, parameter as u32, arg)?;
        }
        self.code.local_get(this).ref_as_non_null().drop_();
        let function = self.emitted_function(function)?;
        self.code.call(function);
        Ok(())
    }

    /// Dispatch a member-extension property's recorded accessor. Its extension receiver and any
    /// context parameters are ordinary accessor arguments in common IR; the dispatch receiver is
    /// the separate object whose table owns the slot.
    fn dispatch_member_extension_property(
        &mut self,
        class: ClassId,
        property: PropertyId,
        setter: bool,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let function = match self.ir.local_property_layouts.get(&property) {
            Some(IrLocalPropertyLayout::MemberExtension {
                getter,
                setter: property_setter,
                ..
            }) => {
                if setter {
                    *property_setter
                } else {
                    Some(*getter)
                }
            }
            // A member property declaring context parameters takes them as leading accessor
            // operands, which dispatches the way a member extension's receiver does.
            Some(IrLocalPropertyLayout::Member {
                getter,
                setter: property_setter,
                context_parameters,
                ..
            }) if !context_parameters.is_empty() => {
                if setter {
                    *property_setter
                } else {
                    *getter
                }
            }
            _ => None,
        }
        .ok_or_else(|| "a member-extension property call with no recorded accessor".to_string())?;
        let params = self.ir.functions[function as usize].params.clone();
        if params.len() != args.len() {
            return Err("a property call whose arguments do not match its accessor".into());
        }
        if self.ir.classes[class as usize].is_interface {
            let key = if setter {
                PlanKey::Setter(property)
            } else {
                PlanKey::Getter(property)
            };
            let number = self.numbers.number(key).ok_or_else(|| {
                "an interface member-extension property with no module-wide number".to_string()
            })?;
            let result = self.ir.functions[function as usize].ret;
            let call = self.numbered_member(number, params, result)?;
            return self.interface_call(call, receiver, args);
        }
        let target = ResolvedPropertyOverrideTarget::Module(property);
        let key = if setter {
            SlotKey::Setter(target)
        } else {
            SlotKey::Getter(target)
        };
        let slot = self
            .file_classes()?
            .tables
            .slot(class, &key)
            .ok_or_else(|| "a member-extension property with no dispatch slot".to_string())?;
        self.dispatch(class, slot, receiver, args, &params, Some(function))
    }

    /// A call through `slot` of the table of `receiver`, statically of `class`.
    fn dispatch(
        &mut self,
        class: ClassId,
        slot: u32,
        receiver: u32,
        args: &[u32],
        params: &[Ty],
        function: Option<FunId>,
    ) -> Result<(), Unsupported> {
        let classes = self.file_classes()?;
        let ty = classes
            .slot_type(class, slot)
            .ok_or("a call through a slot with no signature")?;
        // An interface's own table is `kotlin.Any`'s: its members are called through their stubs.
        let table_type = match classes.forms[class as usize].table_type {
            Some(table_type) => table_type,
            None if slot < AnyMember::ALL.len() as u32 => self.runtime.objects.any_table,
            None => return Err("a call through an interface's own table".to_string()),
        };
        let this = self.local(REFERENCE);
        self.value(receiver, self.object_type(class))?;
        self.code.local_tee(this);
        for (parameter, (&arg, &param)) in args.iter().zip(params).enumerate() {
            match function {
                Some(function) => self.function_argument(function, parameter as u32, arg)?,
                None => self.argument(arg, param)?,
            }
        }
        self.code.local_get(this);
        self.table_of_object();
        self.code
            .ref_cast(false, HeapType::Concrete(table_type))
            .struct_get(table_type, slot_field(slot))
            .call_ref(ty);
        Ok(())
    }

    /// A call of `callable`, a member of `owner`, a class another file of the module declares:
    /// through the slot the module plan numbers it, in the table type every file reads from the
    /// plan (`super::super::module_tables`).
    fn planned_dispatch(
        &mut self,
        owner: krusty::types::TypeName,
        callable: krusty::fir::CallableId,
        params: &[Ty],
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let table = self.planned_tables[&owner].clone()?;
        let slot = self
            .plan
            .table(owner)
            .and_then(Result::ok)
            .and_then(|planned| {
                planned
                    .slots
                    .get(&krusty::backend::class_tables::module_slots::PlanKey::Callable(callable))
                    .copied()
            })
            .ok_or("a member with no module-wide slot")?;
        let ty = table
            .slot_types
            .get(slot as usize)
            .copied()
            .flatten()
            .ok_or("a call through a slot with no signature")?;
        if params.len() != args.len() {
            return Err("a call whose arguments do not match its parameters".into());
        }
        let this = self.local(REFERENCE);
        self.value(receiver, Ty::obj_name(owner))?;
        self.code.local_tee(this);
        for (&arg, &param) in args.iter().zip(params) {
            self.argument(arg, param)?;
        }
        self.code.local_get(this);
        self.table_of_object();
        self.code
            .ref_cast(false, HeapType::Concrete(table.table_type))
            .struct_get(table.table_type, slot_field(slot))
            .call_ref(ty);
        Ok(())
    }

    /// The member of this module's interfaces numbered `number`, taking `params` after its
    /// receiver and answering `result`.
    fn numbered_member(
        &mut self,
        number: u32,
        params: Vec<Ty>,
        result: Ty,
    ) -> Result<InterfaceCall, Unsupported> {
        let signature = member_signature(&params, result)?;
        let member = self.runtime.objects.interfaces.numbered(
            self.module,
            self.module_name,
            number,
            signature,
        )?;
        Ok(InterfaceCall { member, params })
    }

    /// The member numbered `number` an object a lambda becomes implements, at the carriers of the
    /// declaration standing there.
    pub(super) fn sam_numbered_member(
        &mut self,
        number: u32,
        params: Vec<Ty>,
        result: Ty,
    ) -> Result<MemberRef, Unsupported> {
        Ok(self.numbered_member(number, params, result)?.member)
    }

    /// The member a SAM conversion implements: the interface function `method`, with its declared
    /// parameters (after the receiver) and result.
    pub(super) fn sam_member(
        &mut self,
        method: CallableId,
    ) -> Result<(MemberRef, Vec<Ty>, Ty), Unsupported> {
        let call = self
            .interface_function(method)?
            .ok_or("a functional interface method with no interface member")?;
        let (_, result) = self
            .numbers
            .function_carriers(PlanKey::Callable(method))
            .ok_or("an interface member with no carriers")?;
        Ok((call.member, call.params, result))
    }

    /// The call through the interface function `callable`, when it is a member of this module's
    /// interfaces.
    fn interface_function(
        &mut self,
        callable: CallableId,
    ) -> Result<Option<InterfaceCall>, Unsupported> {
        let key = PlanKey::Callable(callable);
        let Some(number) = self.numbers.number(key) else {
            return Ok(None);
        };
        let (params, result) = self
            .numbers
            .function_carriers(key)
            .ok_or("an interface member with no carriers")?;
        self.numbered_member(number, params.to_vec(), result)
            .map(Some)
    }

    /// The call through the getter, or with `setter` the setter, of `property`, when it is a
    /// property of this module's interfaces.
    fn interface_accessor(
        &mut self,
        property: PropertyId,
        setter: bool,
    ) -> Result<Option<InterfaceCall>, Unsupported> {
        let key = if setter {
            PlanKey::Setter(property)
        } else {
            PlanKey::Getter(property)
        };
        let Some(number) = self.numbers.number(key) else {
            return Ok(None);
        };
        let (operands, ty) = self
            .numbers
            .property_carriers(key)
            .ok_or("an interface property with no carriers")?;
        let (params, result) = operand_accessor_types(operands.iter().copied(), ty, setter);
        self.numbered_member(number, params, result).map(Some)
    }

    /// The call through the member of a source module's interface the dependency declaration
    /// `target` is, by the identity that module published for it.
    fn dependency_interface_function(
        &mut self,
        target: ExternalCallableId,
        params: Option<&[Ty]>,
    ) -> Result<Option<InterfaceCall>, Unsupported> {
        let Some(identity) = self
            .callables
            .callable(target)
            .and_then(|fact| fact.dependency_callable.as_ref())
        else {
            return Ok(None);
        };
        let Some(member) = self
            .runtime
            .objects
            .interfaces
            .identified(&member_identity(identity))
        else {
            return Ok(None);
        };
        let params = params
            .ok_or("a call through a dependency's interface member with no parameter types")?;
        Ok(Some(InterfaceCall {
            member,
            params: params.to_vec(),
        }))
    }

    /// The value a call through `member` left on the stack as the `result` the caller declares,
    /// read out of the reference the member answers where the two are carried differently.
    fn answer_as(&mut self, member: MemberRef, result: Ty) -> Result<(), Unsupported> {
        let ty = self.runtime.objects.interfaces.ty(member);
        let (_, answered) = self
            .module
            .func_signature(ty)
            .ok_or("an interface member with no signature")?;
        match answered[..] {
            [REFERENCE] => self.coerce_emitted_value(any(), result),
            _ => Ok(()),
        }
    }

    /// `receiver.f(args)` through the stub of an interface member.
    fn interface_call(
        &mut self,
        call: InterfaceCall,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        if call.params.len() != args.len() {
            return Err("a call whose arguments do not match its parameters".into());
        }
        if !self.ir.null_receiver_is_unchecked.wasm {
            self.runtime
                .null_receiver_throws(self.module, self.classifiers)?;
        }
        self.value(receiver, any())?;
        for (arg, param) in args.iter().zip(&call.params) {
            self.argument(*arg, *param)?;
        }
        let stub = self
            .runtime
            .objects
            .interfaces
            .stub(self.module, call.member);
        self.code.call(stub);
        Ok(())
    }

    /// `receiver.f(args)` for an interface member redeclaring one of `kotlin.Any`'s, through the
    /// slot every object's table holds it in.
    fn any_member_call(
        &mut self,
        slot: u32,
        callable: CallableId,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let (params, _) = self
            .numbers
            .function_carriers(PlanKey::Callable(callable))
            .ok_or("an interface member with no carriers")?;
        let params = params.to_vec();
        if params.len() != args.len() {
            return Err("a call whose arguments do not match its parameters".into());
        }
        let this = self.local(REFERENCE);
        self.value(receiver, any())?;
        self.code.local_tee(this);
        for (arg, param) in args.iter().zip(&params) {
            self.argument(*arg, *param)?;
        }
        self.code.local_get(this);
        self.table_of_object();
        let any_table = self.runtime.objects.any_table;
        self.code
            .struct_get(any_table, slot)
            .call_ref(self.runtime.objects.any_slot_types[slot as usize]);
        Ok(())
    }

    /// Replace the object on the stack with its dispatch table, as `$AnyTable`.
    pub(super) fn table_of_object(&mut self) {
        let object = self.runtime.objects.object;
        self.code
            .ref_cast(false, HeapType::Concrete(object))
            .struct_get(object, 0);
    }

    /// A call to member `function` of this file. Common lowering already dispatches an
    /// overridable function and leaves a `super` call direct, so a function with a body is
    /// called directly here. A bodiless (abstract) member has nothing to call directly: it is
    /// reached through its class's dispatch slot, as an override the receiver's own table
    /// answers.
    pub(super) fn local_member_call(
        &mut self,
        function: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let declaration = &self.ir.functions[function as usize];
        let class = declaration
            .dispatch_receiver
            .filter(|_| declaration.body.is_none())
            .and_then(|owner| self.classes.and(self.ir.class_id_by_name(owner)));
        if let Some(class) = class {
            let tables = &self.file_classes()?.tables;
            let key = function_key(self.ir, class, function);
            if !tables.table(class).direct_methods.contains(&function)
                && tables.slot(class, &key).is_some()
            {
                return self.dispatch_function(class, function, receiver, args);
            }
            // An abstract member of an interface a KLIB lowering unit installed has no class
            // slot and no source callable: it is numbered after the module's members, and a call
            // through it goes to the stub of that number.
            if self.ir.classes[class as usize].is_interface {
                let installed = PlanKey::Installed(function);
                let numbers = &tables.numbers;
                if let Some(number) = numbers.number(installed) {
                    let (params, result) = numbers
                        .function_carriers(installed)
                        .ok_or("an installed interface member with no carriers")?;
                    let (params, result) = (params.to_vec(), result);
                    let call = self.numbered_member(number, params, result)?;
                    return self.interface_call(call, receiver, args);
                }
            }
        }
        self.direct_member_call(function, receiver, args)
    }

    /// A call to member `function` of this file, without dispatch.
    pub(super) fn direct_member_call(
        &mut self,
        function: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let declaration = &self.ir.functions[function as usize];
        let owner = declaration
            .dispatch_receiver
            .ok_or("a member call to a function without a receiver")?;
        if declaration.body.is_none() {
            return Err(format!(
                "a direct call to the abstract `{}`",
                declaration.name
            ));
        }
        let params = declaration.params.clone();
        if params.len() != args.len() {
            return Err("a call whose arguments do not match its parameters".into());
        }
        self.value(receiver, Ty::obj_name(owner))?;
        for (parameter, &arg) in args.iter().enumerate() {
            self.function_argument(function, parameter as u32, arg)?;
        }
        let function = self.emitted_function(function)?;
        self.code.call(function);
        Ok(())
    }

    /// `super.f(args)` for a method of a superclass an earlier file laid out, called directly. The
    /// call's parameter and result types are carried as that file's function takes and answers.
    fn laid_out_super_call(
        &mut self,
        callable: CallableId,
        (params, ret): (&[Ty], Ty),
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let (function, ty) = self
            .file_classes()?
            .laid_out_method(callable)
            .ok_or("a `super` call to a member of another file")?;
        let (carried, results) = self
            .module
            .func_signature(ty)
            .ok_or("a `super` call to a function of no function type")?;
        let mut expected = vec![REFERENCE];
        for param in params {
            expected.push(super::parameter_carrier_of(*param)?);
        }
        if params.len() != args.len()
            || carried != expected
            || results != carrier(ret)?.into_iter().collect::<Vec<_>>()
        {
            return Err(
                "a `super` call to a member of another file carried differently".to_string(),
            );
        }
        self.value(receiver, any())?;
        for (&arg, param) in args.iter().zip(params) {
            self.argument(arg, *param)?;
        }
        self.code.call(function);
        Ok(())
    }

    /// A member call the frontend selected: a virtual one, or a `super` one.
    pub(super) fn member_call(
        &mut self,
        callee: &Callee,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        match callee {
            Callee::Virtual {
                owner,
                target: Some(target),
                params,
                ..
            } => {
                let call = match target {
                    IrVirtualTarget::Function(ResolvedFunctionOverrideTarget::Module(callable))
                    | IrVirtualTarget::DelegatedFunction {
                        overridden: ResolvedFunctionOverrideTarget::Module(callable),
                        ..
                    } => {
                        if let Some(slot) = self.numbers.fixed_slot(*callable) {
                            return self.any_member_call(slot, *callable, receiver, args);
                        }
                        self.interface_function(*callable)?
                    }
                    IrVirtualTarget::Function(ResolvedFunctionOverrideTarget::External(target))
                    | IrVirtualTarget::DelegatedFunction {
                        overridden: ResolvedFunctionOverrideTarget::External(target),
                        ..
                    } => {
                        let params = params.as_ref().map(|(params, _)| &params[..]);
                        self.dependency_interface_function(*target, params)?
                    }
                    IrVirtualTarget::PropertyGetter(ResolvedPropertyOverrideTarget::Module(
                        property,
                    ))
                    | IrVirtualTarget::DelegatedPropertyGetter {
                        overridden: ResolvedPropertyOverrideTarget::Module(property),
                        ..
                    } => self.interface_accessor(*property, false)?,
                    IrVirtualTarget::PropertySetter(ResolvedPropertyOverrideTarget::Module(
                        property,
                    ))
                    | IrVirtualTarget::DelegatedPropertySetter {
                        overridden: ResolvedPropertyOverrideTarget::Module(property),
                        ..
                    } => self.interface_accessor(*property, true)?,
                    _ => None,
                };
                if let Some(call) = call {
                    let member = call.member;
                    self.interface_call(call, receiver, args)?;
                    // The overridden interface member answers for a delegating class's forwarder:
                    // `Channel<Int>`'s declares the `Int` where `Channel<E>` answers a box.
                    return match (target, params) {
                        (
                            IrVirtualTarget::DelegatedFunction { .. }
                            | IrVirtualTarget::DelegatedPropertyGetter { .. },
                            Some((_, result)),
                        ) => self.answer_as(member, *result),
                        _ => Ok(()),
                    };
                }
                if let (
                    None,
                    IrVirtualTarget::Function(ResolvedFunctionOverrideTarget::Module(callable))
                    | IrVirtualTarget::DelegatedFunction {
                        overridden: ResolvedFunctionOverrideTarget::Module(callable),
                        ..
                    },
                    Some((params, _)),
                ) = (self.ir.class_id_by_name(*owner), target, params)
                {
                    if self.planned_tables.contains_key(owner) {
                        return self.planned_dispatch(*owner, *callable, params, receiver, args);
                    }
                }
                let class = self
                    .classes
                    .and(self.ir.class_id_by_name(*owner))
                    .ok_or("a call to a library member")?;
                match target {
                    IrVirtualTarget::Function(ResolvedFunctionOverrideTarget::Module(callable))
                    | IrVirtualTarget::DelegatedFunction {
                        overridden: ResolvedFunctionOverrideTarget::Module(callable),
                        ..
                    } => {
                        let function = *self
                            .ir
                            .checked_callable_functions
                            .get(callable)
                            .ok_or("a call to a member of another file")?;
                        self.dispatch_function(class, function, receiver, args)
                    }
                    IrVirtualTarget::PropertyGetter(ResolvedPropertyOverrideTarget::Module(
                        property,
                    ))
                    | IrVirtualTarget::DelegatedPropertyGetter {
                        overridden: ResolvedPropertyOverrideTarget::Module(property),
                        ..
                    } => match self.ir.local_property_layouts.get(property) {
                        Some(IrLocalPropertyLayout::MemberExtension { .. }) => self
                            .dispatch_member_extension_property(
                                class, *property, false, receiver, args,
                            ),
                        Some(IrLocalPropertyLayout::Member {
                            context_parameters, ..
                        }) if !context_parameters.is_empty() => self
                            .dispatch_member_extension_property(
                                class, *property, false, receiver, args,
                            ),
                        _ if args.is_empty() => self.property_read(None, *property, Some(receiver)),
                        _ => self.context_member_accessor(*property, false, receiver, args),
                    },
                    IrVirtualTarget::PropertySetter(ResolvedPropertyOverrideTarget::Module(
                        property,
                    ))
                    | IrVirtualTarget::DelegatedPropertySetter {
                        overridden: ResolvedPropertyOverrideTarget::Module(property),
                        ..
                    } => match self.ir.local_property_layouts.get(property) {
                        Some(IrLocalPropertyLayout::MemberExtension { .. }) => self
                            .dispatch_member_extension_property(
                                class, *property, true, receiver, args,
                            ),
                        Some(IrLocalPropertyLayout::Member {
                            context_parameters, ..
                        }) if !context_parameters.is_empty() => self
                            .dispatch_member_extension_property(
                                class, *property, true, receiver, args,
                            ),
                        _ if args.len() == 1 => {
                            self.property_write(None, *property, Some(receiver), args[0])
                        }
                        _ => self.context_member_accessor(*property, true, receiver, args),
                    },
                    _ => Err("a call to a library member".to_string()),
                }
            }
            Callee::Super {
                kind: IrSuperCallKind::Function,
                declaration: Some(ResolvedFunctionOverrideTarget::Module(callable)),
                params,
                ret,
                ..
            } => match self.ir.checked_callable_functions.get(callable) {
                Some(&function) => {
                    let function = self.super_target(callee, function)?;
                    self.super_method(function, *ret, receiver, args)
                }
                None => self.laid_out_super_call(*callable, (params, *ret), receiver, args),
            },
            Callee::Super {
                owner,
                kind: IrSuperCallKind::Function,
                declaration: Some(ResolvedFunctionOverrideTarget::External(target)),
                params,
                ret,
                ..
            } => match self.ir.dependency_methods.get(target) {
                // The dependency member is a method of a class this file materializes.
                Some(&function) => self.direct_member_call(function, receiver, args),
                None => match self.runtime_base_member(*owner, *target) {
                    Some(member) => self.runtime_base_super_call(member, receiver, args, *ret),
                    None => self.dependency_super_call(*target, params.len(), *ret, receiver, args),
                },
            },
            Callee::Super {
                owner,
                kind: IrSuperCallKind::PropertyGetter(property),
                ret,
                ..
            } => self.super_property((*owner, *ret), *property, false, receiver, args),
            Callee::Super {
                owner,
                kind: IrSuperCallKind::PropertySetter(property),
                ret,
                ..
            } => self.super_property((*owner, *ret), *property, true, receiver, args),
            Callee::Super { .. } => Err("a `super` call to a library member".to_string()),
            _ => Err("a member call through this calling convention".to_string()),
        }
    }

    /// The `kotlin.Any` member a `super` call to `target` reaches through `owner`, when the runtime
    /// owns the members of the base declaring `target`: `kotlin.Any` itself, or a runtime exception
    /// class, whose `toString` is `kotlin.Throwable`'s.
    fn runtime_base_member(
        &self,
        owner: TypeName,
        target: krusty::fir::ExternalCallableId,
    ) -> Option<RuntimeBaseMember> {
        // The call runs the declaration it selected, which `owner` may inherit from such a base
        // through classes that do not override it.
        let declaration = self.callables.callable(target)?;
        let implementer = match declaration.declaration_owner {
            Some(krusty::types::SemanticCallableOwner::Classifier(implementer)) => implementer,
            _ => owner,
        };
        let throwable = if implementer == krusty::types::wk::any() {
            false
        } else if super::super::classes::is_runtime_exception(self.classifiers, implementer) {
            true
        } else {
            return None;
        };
        let member = krusty::backend::class_tables::any_member_of_declaration(declaration)?;
        Some(RuntimeBaseMember { member, throwable })
    }

    /// `super.equals(other)`, `super.hashCode()` or `super.toString()` to a base the runtime owns:
    /// that base's own body, which the runtime defines.
    fn runtime_base_super_call(
        &mut self,
        RuntimeBaseMember { member, throwable }: RuntimeBaseMember,
        receiver: u32,
        args: &[u32],
        ret: Ty,
    ) -> Result<(), Unsupported> {
        let any = Ty::obj_name(krusty::types::wk::any());
        self.value(receiver, any)?;
        let (function, result) = match (member, args) {
            (AnyMember::Equals, [other]) => {
                self.value(*other, Ty::nullable(any))?;
                (self.runtime.objects.identity_equals, Ty::Boolean)
            }
            (AnyMember::HashCode, []) => (self.runtime.identity.hash_code, Ty::Int),
            (AnyMember::ToString, []) => (
                self.runtime.base_to_string(self.module, throwable),
                Ty::String,
            ),
            _ => {
                return Err("a `super` call to a `kotlin.Any` member with other operands".into());
            }
        };
        self.code.call(function);
        self.coerce_emitted_value(result, ret)
    }

    /// A getter or setter of a class member property that declares context parameters: `args` are
    /// its contexts, then, for the setter, the written value.
    fn context_member_accessor(
        &mut self,
        property: PropertyId,
        setter: bool,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let (class, index) = self.member_property(None, property)?;
        let Some(IrLocalPropertyLayout::Member {
            context_parameters,
            ty,
            ..
        }) = self.ir.local_property_layouts.get(&property).cloned()
        else {
            return Err(
                "an accessor call with arguments on a property that is not a class member"
                    .to_string(),
            );
        };
        let mut params = context_parameters;
        if setter {
            params.push(ty);
        }
        if params.len() != args.len() {
            return Err("an accessor call whose arguments do not match its parameters".to_string());
        }
        let declared = self.ir.classes[class as usize].properties[index].clone();
        let role = if setter {
            AccessorRole::Setter
        } else {
            AccessorRole::Getter
        };
        match self.member_access(class, index, role) {
            Some(MemberPropertyAccess::Dispatch(slot)) => {
                self.dispatch(class, slot, receiver, args, &params, None)
            }
            Some(MemberPropertyAccess::Accessor(accessor)) => {
                self.direct_member_call(accessor, receiver, args)
            }
            Some(MemberPropertyAccess::Field(_)) | None => Err(format!(
                "a property with context parameters and no accessor (`{}`)",
                declared.name
            )),
        }
    }

    /// The class property a checked property identity names, and its index there.
    /// The class and property index serving `target`. At a checked operation this is the layout at
    /// the operation's dispatch class, so a call-site copy of an inline object reaches its own
    /// storage and accessors; without one it is the declaration's.
    fn member_property(
        &self,
        operation: Option<u32>,
        target: PropertyId,
    ) -> Result<(ClassId, usize), Unsupported> {
        let layout = match operation {
            Some(operation) => self.ir.property_layout_at(operation, target).map_err(|_| {
                "a copied property with no projection onto its dispatch class".to_string()
            })?,
            None => self.ir.local_property_layouts.get(&target).cloned(),
        };
        match layout {
            Some(IrLocalPropertyLayout::Member {
                class, property, ..
            }) if self.classes.is_some() => Ok((class, property as usize)),
            Some(_) => Err("a property that is not a class member".to_string()),
            None => Err("a property of another file".to_string()),
        }
    }

    /// A member read common realization left for this backend (`receiver.p`).
    pub(super) fn realized_property_read(
        &mut self,
        operation: u32,
        receiver: u32,
    ) -> Result<(), Unsupported> {
        // A generated member's declaration is recorded on the node: it has no checked property.
        if let IrExpr::PropertyRead {
            owner,
            declaration: Some(declaration),
            ..
        } = self.ir.expr(operation)
        {
            let class = self
                .ir
                .class_id_by_name(*owner)
                .ok_or_else(|| "a generated property read on an undeclared class".to_string())?;
            self.read_member_property(class, *declaration as usize, receiver)?;
            return Ok(());
        }
        let target = self.realized_property(operation)?;
        self.property_read(Some(operation), target, Some(receiver))
    }

    /// A member write common realization left for this backend (`receiver.p = value`).
    pub(super) fn realized_property_write(
        &mut self,
        operation: u32,
        receiver: u32,
        value: u32,
    ) -> Result<(), Unsupported> {
        let target = self.realized_property(operation)?;
        self.property_write(Some(operation), target, Some(receiver), value)
    }

    fn realized_property(&self, operation: u32) -> Result<PropertyId, Unsupported> {
        self.file_classes()?
            .realized_property(operation)
            .ok_or_else(|| "a member property access with no checked property".to_string())
    }

    pub(super) fn property_read(
        &mut self,
        operation: Option<u32>,
        target: PropertyId,
        receiver: Option<u32>,
    ) -> Result<(), Unsupported> {
        let declared_ty = if let Some(entry) = receiver
            .is_none()
            .then(|| self.module_accessor_property(target))
            .flatten()
        {
            // Another file's property realized through accessors also has a storage record when
            // its defining file was lowered first; the accessor entry is its access path.
            self.initialize_storage_owner(target)?;
            self.code.call(entry.getter);
            entry.ty
        } else if let Some(storage) = receiver
            .is_none()
            .then(|| self.top_level_property(target))
            .transpose()?
            .flatten()
        {
            if !storage.direct_read {
                return Err("a top-level property read that requires an accessor".to_string());
            }
            self.initialize_storage_owner(target)?;
            self.code.global_get(storage.global);
            // A `lateinit` property's storage is read through its guard, as a read of the
            // storage in its own file is, unless it is the raw read `isInitialized` makes.
            if operation.is_none_or(|read| !self.ir.lateinit_initialization_probes.contains(&read))
            {
                if let Some(name) = self.lateinit_top_level_name(target) {
                    let Some(reference @ ValType::Ref { .. }) = carrier(storage.ty)? else {
                        return Err("a `lateinit` read without a reference carrier".to_string());
                    };
                    self.guard_lateinit(reference, &name)?;
                }
            }
            storage.ty
        } else if let Some((receiver_id, call)) = receiver
            .map(|receiver_id| {
                Ok::<_, Unsupported>((receiver_id, self.interface_accessor(target, false)?))
            })
            .transpose()?
            .and_then(|(receiver_id, call)| call.map(|call| (receiver_id, call)))
        {
            let (_, ty) = self
                .numbers
                .property_carriers(PlanKey::Getter(target))
                .ok_or("an interface property with no carriers")?;
            self.interface_call(call, receiver_id, &[])?;
            ty
        } else if let Some(entry) = (!self.ir.local_property_layouts.contains_key(&target))
            .then(|| self.module_member_property(target))
            .transpose()?
            .flatten()
        {
            let receiver = receiver.ok_or_else(|| {
                "a receiver-less read of a cross-file member property".to_string()
            })?;
            self.value(receiver, Ty::obj_name(entry.owner))?;
            self.code.call(entry.getter);
            entry.ty
        } else {
            let (class, index) = self.member_property(operation, target)?;
            let receiver = receiver.ok_or_else(|| {
                format!(
                    "a receiver-less read of `{}`",
                    self.ir.classes[class as usize].properties[index].name
                )
            })?;
            self.read_member_property(class, index, receiver)?
        };
        if let Some(id) = operation {
            match self.type_of(id)? {
                Some(target_ty) => self.coerce_emitted_value(declared_ty, target_ty)?,
                None if carrier(declared_ty)?.is_some() => {
                    self.code.drop_();
                }
                None => {}
            }
        }
        Ok(())
    }

    /// A member property read of `class`'s property `index` through its getter, dispatch slot or
    /// field; the type it leaves on the stack is the property's declared type.
    fn read_member_property(
        &mut self,
        class: ClassId,
        index: usize,
        receiver: u32,
    ) -> Result<Ty, Unsupported> {
        let property = self.ir.classes[class as usize].properties[index].clone();
        match self.member_access(class, index, AccessorRole::Getter) {
            Some(MemberPropertyAccess::Dispatch(slot)) => {
                self.dispatch(class, slot, receiver, &[], &[], None)?;
            }
            Some(MemberPropertyAccess::Accessor(getter)) => {
                self.direct_member_call(getter, receiver, &[])?;
            }
            Some(MemberPropertyAccess::Field(field)) => {
                self.guarded_field_read(receiver, class, field)?;
                // The field keeps its storage type (and stores `Unit` fields as a reference).
                // Callers of the read see the public type: the checker lowers a read of the
                // field itself as a field access, so a property read that remains is the
                // default getter.
                let raw = property
                    .storage_ty
                    .unwrap_or(self.ir.classes[class as usize].fields[field as usize].ty);
                let stored = if raw == Ty::Unit {
                    Ty::nullable(Ty::Unit)
                } else {
                    raw
                };
                if stored != property.ty {
                    self.coerce_emitted_value(stored, property.ty)?;
                }
            }
            None => {
                return Err(format!(
                    "a property with neither storage nor a getter (`{}`)",
                    property.name
                ))
            }
        }
        Ok(property.ty)
    }

    /// How an access to property `index` of `class` is carried out, through this file's tables.
    fn member_access(
        &self,
        class: ClassId,
        index: usize,
        role: AccessorRole,
    ) -> Option<MemberPropertyAccess<u32>> {
        member_property_access(self.ir, class, index, role, |key| {
            self.file_classes().ok()?.tables.slot(class, key)
        })
    }

    pub(super) fn property_write(
        &mut self,
        operation: Option<u32>,
        target: PropertyId,
        receiver: Option<u32>,
        value: u32,
    ) -> Result<(), Unsupported> {
        if receiver.is_none() {
            if let Some(entry) = self.module_accessor_property(target) {
                let setter = entry
                    .setter
                    .ok_or_else(|| "a read-only cross-file property was written".to_string())?;
                self.value(value, entry.ty)?;
                self.initialize_storage_owner(target)?;
                self.code.call(setter);
                return Ok(());
            }
            if let Some(storage) = self.top_level_property(target)? {
                if !storage.mutable {
                    return Err("an assignment to an immutable top-level property".to_string());
                }
                if !storage.direct_write {
                    return Err("a top-level property write that requires an accessor".to_string());
                }
                self.value(value, storage.ty)?;
                self.initialize_storage_owner(target)?;
                self.code.global_set(storage.global);
                return Ok(());
            }
        }
        if let Some(receiver) = receiver {
            if let Some(call) = self.interface_accessor(target, true)? {
                return self.interface_call(call, receiver, &[value]);
            }
        }
        if !self.ir.local_property_layouts.contains_key(&target) {
            if let Some(entry) = self.module_member_property(target)? {
                let receiver = receiver.ok_or_else(|| {
                    "a receiver-less write of a cross-file member property".to_string()
                })?;
                let setter = entry
                    .setter
                    .ok_or_else(|| "a read-only cross-file property was written".to_string())?;
                self.value(receiver, Ty::obj_name(entry.owner))?;
                self.value(value, entry.ty)?;
                self.code.call(setter);
                return Ok(());
            }
        }
        let (class, index) = self.member_property(operation, target)?;
        let property = self.ir.classes[class as usize].properties[index].clone();
        let receiver =
            receiver.ok_or_else(|| format!("a receiver-less write of `{}`", property.name))?;
        match self.member_access(class, index, AccessorRole::Setter) {
            Some(MemberPropertyAccess::Dispatch(slot)) => {
                self.dispatch(class, slot, receiver, &[value], &[property.ty], None)
            }
            Some(MemberPropertyAccess::Accessor(setter)) => {
                self.direct_member_call(setter, receiver, &[value])
            }
            Some(MemberPropertyAccess::Field(field)) => {
                self.field_write(receiver, class, field, value)
            }
            None => Err(format!(
                "a property with neither storage nor a setter (`{}`)",
                property.name
            )),
        }
    }

    /// The program-wide entry reserved for an ordinary member property another source file owns.
    /// The local module record and registry entry were produced from the same checked declaration;
    /// validate that exact join rather than reconstructing an accessor from its spelling.
    fn module_member_property(
        &self,
        target: PropertyId,
    ) -> Result<Option<MemberProperty>, Unsupported> {
        let Some(entry) = self.properties.member(target) else {
            return Ok(None);
        };
        let declaration = self
            .ir
            .referenced_module_properties
            .get(&target)
            .ok_or_else(|| "a cross-file member property with no module record".to_string())?;
        if declaration.owner != Some(entry.owner)
            || declaration.ty != entry.ty
            || declaration.mutable != entry.setter.is_some()
            || *entry.parameters
                != *krusty::backend::receiver_property_accessors::record_parameters(declaration)
        {
            return Err("a cross-file member property disagrees with its module record".into());
        }
        Ok(Some(entry))
    }

    /// An access to an extension or context property another file of the module declares: a call
    /// of its getter or setter entry with the dispatch receiver of a member, then `declared` (its
    /// context arguments, then its extension receiver), then a written value, in that order. A
    /// member of an interface has no entry of its own: its accessors are the interface's members.
    pub(super) fn module_receiver_property(
        &mut self,
        target: PropertyId,
        dispatch_receiver: Option<u32>,
        declared: &[u32],
        value: Option<u32>,
    ) -> Result<(), Unsupported> {
        if self.ir.local_property_layouts.contains_key(&target) {
            return Err("an extension or context property access left unrealized".to_string());
        }
        if let Some(receiver) = dispatch_receiver {
            if let Some(call) = self.interface_accessor(target, value.is_some())? {
                let operands = declared.iter().copied().chain(value).collect::<Vec<_>>();
                return self.interface_call(call, receiver, &operands);
            }
        }
        let (getter, setter, ty, parameters) = match dispatch_receiver {
            Some(receiver) => {
                let entry = self.module_member_property(target)?.ok_or_else(|| {
                    "a cross-file member extension or context property with no module entry"
                        .to_string()
                })?;
                self.value(receiver, Ty::obj_name(entry.owner))?;
                (entry.getter, entry.setter, entry.ty, entry.parameters)
            }
            None => {
                let entry = self.properties.accessor(target).ok_or_else(|| {
                    "a cross-file extension or context property with no module entry".to_string()
                })?;
                (entry.getter, entry.setter, entry.ty, entry.parameters)
            }
        };
        if parameters.len() != declared.len() {
            return Err("a cross-file accessor call whose operands do not match its entry".into());
        }
        for (&operand, &parameter) in declared.iter().zip(parameters.iter()) {
            self.argument(operand, parameter)?;
        }
        let entry = match value {
            None => getter,
            Some(value) => {
                let setter = setter
                    .ok_or_else(|| "a read-only cross-file property was written".to_string())?;
                self.value(value, ty)?;
                setter
            }
        };
        if dispatch_receiver.is_none() {
            self.initialize_storage_owner(target)?;
        }
        self.code.call(entry);
        Ok(())
    }

    /// The entries of a receiver-less property another file realizes through its accessors.
    fn module_accessor_property(&self, target: PropertyId) -> Option<AccessorProperty> {
        if self.ir.local_property_layouts.contains_key(&target) {
            return None;
        }
        self.properties.accessor(target)
    }

    /// The name of the top-level property `target` when it is `lateinit`, as this file declares it
    /// or as another file of the module declared it.
    fn lateinit_top_level_name(&self, target: PropertyId) -> Option<String> {
        if let Some(IrLocalPropertyLayout::TopLevelStorage { storage, .. }) =
            self.ir.local_property_layouts.get(&target)
        {
            let declaration = self.ir.statics.get(*storage as usize)?;
            return declaration.is_lateinit.then(|| declaration.name.clone());
        }
        let reference = self.ir.referenced_module_properties.get(&target)?;
        reference
            .flags
            .has(krusty::fir::DeclarationFlags::LATEINIT)
            .then(|| reference.name.clone())
    }

    /// The storage selected for a receiver-less property in this or an earlier source file.
    /// Property identity, never spelling, is the cross-file key.
    fn top_level_property(
        &self,
        target: PropertyId,
    ) -> Result<Option<TopLevelProperty>, Unsupported> {
        if let Some(layout) = self.ir.local_property_layouts.get(&target) {
            return match layout {
                IrLocalPropertyLayout::TopLevelStorage {
                    storage,
                    qualifier: None,
                    ..
                } => {
                    let declaration = self
                        .ir
                        .statics
                        .get(*storage as usize)
                        .ok_or_else(|| "an invalid top-level property storage".to_string())?;
                    let global = self
                        .globals
                        .get(*storage as usize)
                        .copied()
                        .ok_or_else(|| "an invalid top-level property global".to_string())?;
                    Ok(Some(TopLevelProperty {
                        global,
                        ty: declaration.ty,
                        mutable: declaration.is_var,
                        direct_read: declaration.accessors.getter
                            != krusty::ir::IrStaticAccessor::Declared,
                        direct_write: declaration.is_var
                            && declaration.accessors.setter
                                != krusty::ir::IrStaticAccessor::Declared,
                    }))
                }
                _ => Ok(None),
            };
        }
        let Some(storage) = self.properties.get(target) else {
            return Ok(None);
        };
        let reference = self
            .ir
            .referenced_module_properties
            .get(&target)
            .ok_or_else(|| "a cross-file property with no module record".to_string())?;
        if !super::super::property_registry::receiverless_storage(reference) {
            return Err("a cross-file property storage with a receiver".to_string());
        }
        if reference.ty != storage.ty || reference.mutable != storage.mutable {
            return Err(
                "a cross-file property storage disagrees with its module record".to_string(),
            );
        }
        Ok(Some(storage))
    }

    /// The physical class selected by a current-file identity or an exact frozen KLIB identity.
    pub(super) fn class_structure(&self, ty: Ty) -> Result<Option<u32>, Unsupported> {
        if self.interface_of_type(ty).is_some() {
            return Ok(None);
        }
        if let Some(class) = self.class_of_type(ty) {
            return Ok(Some(self.file_classes()?.structure(class)));
        }
        let Some(identity) = ty
            .non_null()
            .obj_internal()
            .and_then(|name| self.classifiers.classifier(name))
            .and_then(|fact| fact.klib_identity.clone())
        else {
            return Ok(None);
        };
        self.laid_out_classes.published_structure(&identity)
    }

    /// `x as C`: the value, cast to the classifier `C` — a class or an interface of the module or
    /// of a library, an array type, `String` or `Any`, tested as `is C` tests it. Kotlin checks
    /// the cast, so a value that is no `C` throws the runtime `ClassCastException` through the
    /// Kotlin exception tag instead of trapping, and, with `non_null`, a null throws as any other
    /// cast to a non-null type does. A cast to a class with a physical layout or to `String` then
    /// reads the checked reference as that structure.
    pub(super) fn cast(
        &mut self,
        arg: u32,
        target: Ty,
        null: super::exceptions::NullOperand,
    ) -> Result<(), Unsupported> {
        let non_null = null != super::exceptions::NullOperand::Passes;
        let tested = target.non_null();
        let structure = if tested.is_array() {
            // An array's values are its array form's objects, even where a library also
            // materializes the array classifier as an ordinary class.
            let (form, _) = self.array_form(tested)?;
            Some(form.object)
        } else {
            match self.interface_of_type(tested) {
                Some(_) => None,
                None => self.class_structure(tested)?,
            }
        };
        self.value(arg, any())?;
        let value = self.local(REFERENCE);
        self.code.local_tee(value);
        self.reference_type_test(tested, true)?;
        self.throw_class_cast_unless()?;
        self.code.local_get(value);
        self.reject_null(REFERENCE, null)?;
        if let Some(structure) =
            structure.filter(|_| self.library_class_with_builtin_instances(tested).is_none())
        {
            self.code.ref_cast(!non_null, HeapType::Concrete(structure));
        } else if tested == Ty::String {
            self.code.ref_cast(!non_null, STRING_HEAP);
        }
        Ok(())
    }

    /// The interface `ty` names, when it is one of this file or numbered for the module.
    pub(super) fn interface_of_type(&self, ty: Ty) -> Option<TypeName> {
        let TyKind::Obj(name, _) = ty.non_null().kind() else {
            return None;
        };
        let interface = match self.ir.class_id_by_name(name) {
            Some(class) => self.ir.classes[class as usize].is_interface,
            None => self.numbers.interface(name).is_some(),
        };
        interface.then_some(name)
    }

    /// Whether a checked `as` to `target` tests the value against a classifier: a class, an
    /// interface or an array type of the program or of a library, `String` and `Any` included.
    /// The checker decided the cast is checked and against which type; the test itself is this
    /// generator's, and a classifier it cannot test declines the cast rather than reading the
    /// value unchecked. A number, a value class carried as its number and `Unit` are read by their
    /// own casts; any other value class travels as an object of its class and is tested as one.
    pub(super) fn is_classifier_cast(&self, target: Ty) -> bool {
        let tested = target.non_null();
        if tested.is_array() {
            return true;
        }
        let TyKind::Obj(name, _) = tested.kind() else {
            return false;
        };
        matches!(carrier(tested), Ok(Some(ValType::Ref { .. })))
            && tested != Ty::Unit
            && self.classifiers.classifier(name).is_none_or(|fact| {
                // The host owns an external interface's values: `as` leaves them unchecked.
                fact.role != Some(krusty::types::ClassifierRole::ExternalInterface)
            })
    }

    /// The structure of `ty`, a value class of this program, whose instances are objects of its
    /// own class.
    pub(super) fn boxed_value_class_structure(&self, ty: Ty) -> Option<u32> {
        let TyKind::Obj(name, _) = ty.non_null().kind() else {
            return None;
        };
        self.classifiers
            .classifier(name)
            .is_some_and(|fact| fact.source && fact.value_underlying.is_some())
            .then(|| self.class_structure(ty.non_null()).ok().flatten())
            .flatten()
    }

    /// The library classifier `ty` names, which no file of the program declares and which has no
    /// structure of its own to test: a library interface, or a library class whose instances are
    /// the program's classes below it and the builtin values below it (`Number`, `StringBuilder`).
    fn library_classifier_of_type(&self, ty: Ty) -> Option<TypeName> {
        let TyKind::Obj(name, _) = ty.non_null().kind() else {
            return None;
        };
        self.classifiers
            .classifier(name)
            .is_some_and(|fact| !fact.source && fact.value_declaration.is_none())
            .then_some(name)
    }

    /// The library class `ty` names when builtin values are below it (`Number` above `Int`) and the
    /// program's classes below it gave it a structure: its values are those classes' objects and
    /// the builtin boxes, which are no objects of that structure.
    fn library_class_with_builtin_instances(&self, ty: Ty) -> Option<TypeName> {
        self.library_classifier_of_type(ty)
            .filter(|&classifier| !self.classifiers.builtin_subtypes(classifier).is_empty())
    }

    /// Replace the reference on the stack with whether it is an instance of the library
    /// classifier `interface` — or null, when `nullable`. Its instances are the program's classes
    /// below it, which record each classifier of their hierarchy, and the builtin values its
    /// builtin subclasses carry (`crate::builtin_instances`).
    fn library_classifier_test(&mut self, interface: TypeName, nullable: bool) {
        if let Some(arity) = self.function_arity(Ty::obj_name(interface)) {
            self.function_type_test(arity, nullable, false);
            return;
        }
        let subtypes = self.classifiers.builtin_subtypes(interface);
        let laid_out = crate::builtin_instances::RuntimeLayouts {
            string_builder: self
                .classifiers
                .is_subclassifier(krusty::types::wk::string_builder(), interface),
        };
        self.runtime
            .builtin_instances(interface, subtypes, laid_out);
        self.interface_test(interface, nullable);
    }

    /// Replace the reference on the stack with whether it is an instance of `interface` — or
    /// null, when `nullable`.
    fn interface_test(&mut self, interface: TypeName, nullable: bool) {
        let value = self.local(REFERENCE);
        self.code.local_set(value);
        let test = self.runtime.objects.interfaces.test(self.module, interface);
        self.code.local_get(value).call(test);
        if nullable {
            self.code.local_get(value).ref_is_null().op(OR32);
        }
    }

    /// `is`, `!is` and `as?`.
    pub(super) fn type_test(
        &mut self,
        op: IrTypeOp,
        arg: u32,
        target: Ty,
    ) -> Result<(), Unsupported> {
        if self.ir.is_reified_template_operation(self.scope, target) {
            // Only a reified declaration's own template tests its unsubstituted parameter; every
            // executed expansion tests the call's type argument instead. The template keeps the
            // operand's effects and then traps, as the declaration's own unlowerable body does.
            // Copied or otherwise executable code that still names the parameter is refused below.
            self.statement(arg)?;
            self.code.unreachable();
            return Ok(());
        }
        if self.type_of(arg)? == Some(Ty::Unit)
            && matches!(op, IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf)
        {
            // `Unit` has no carrier, so its one instance is known statically: it is a `Unit` and
            // an `Any`, and implements nothing else.
            let tested = target.non_null();
            let is = tested == Ty::Unit
                || matches!(tested.kind(), TyKind::Obj(name, _) if name == krusty::types::wk::any());
            self.statement(arg)?;
            self.code
                .i32_const(i32::from(is == matches!(op, IrTypeOp::InstanceOf)));
            return Ok(());
        }
        let nullable = matches!(target.kind(), TyKind::Nullable(_)) && op != IrTypeOp::SafeCast;
        let tested = target.non_null();
        // A primitive's or an unsigned number's instances are its boxes, one box type per
        // classifier (see `crate::boxes`).
        let scalar_box = if crate::boxes::is_boxed_scalar(tested) {
            self.boxed_form(tested)?
        } else {
            None
        };
        let value = self.local(REFERENCE);
        // Box scalar operands to `any` and test their box struct, matching `cast`.
        self.value(arg, any())?;
        self.code.local_tee(value);
        if let Some(form) = scalar_box {
            self.code
                .ref_test(nullable, HeapType::Concrete(form.structure));
        } else {
            self.reference_type_test(tested, nullable)?;
        }
        match op {
            IrTypeOp::NotInstanceOf => {
                self.code.op(EQZ32);
            }
            IrTypeOp::SafeCast => {
                let (result, cast) = if tested == Ty::String {
                    (STRING, Some(STRING_HEAP))
                } else {
                    (REFERENCE, None)
                };
                self.code.if_(BlockType::Value(result)).local_get(value);
                if let Some(heap) = cast {
                    self.code.ref_cast(true, heap);
                }
                self.code.else_().ref_null(HeapType::None).end();
            }
            _ => {}
        }
        Ok(())
    }

    /// Replace the reference on the stack with whether it is an instance of the reference type
    /// `tested` — or null, when `nullable`.
    pub(super) fn reference_type_test(
        &mut self,
        tested: Ty,
        nullable: bool,
    ) -> Result<(), Unsupported> {
        if let Some(arity) = self.function_arity(tested) {
            self.function_type_test(arity, nullable, self.is_suspend_function_type(tested));
            return Ok(());
        }
        match tested.kind() {
            // `Nothing` has no instance: `is Nothing` never holds, and `is Nothing?` holds only
            // for null, which is what a test against the bottom heap type answers.
            TyKind::Nothing => {
                self.code.ref_test(nullable, HeapType::None);
            }
            TyKind::STRING => {
                self.code.ref_test(nullable, STRING_HEAP);
            }
            TyKind::Obj(name, _) if name == krusty::types::wk::any() => {
                self.code.ref_test(nullable, HeapType::Eq);
            }
            // A `KClass` is the runtime's class token: the one object a class literal evaluates
            // to, so the test is its structure's.
            TyKind::Obj(name, _) if name == krusty::types::wk::kclass() => {
                let token = self.runtime.class_tokens.structure;
                self.code.ref_test(nullable, HeapType::Concrete(token));
            }
            TyKind::Obj(name, _)
                if self
                    .classifiers
                    .classifier(name)
                    .is_some_and(|fact| fact.runtime_exception.is_some()) =>
            {
                let structure =
                    self.runtime
                        .exception_class(self.module, self.classifiers, name)?;
                self.code.ref_test(nullable, HeapType::Concrete(structure));
            }
            // `Unit` has no carrier, so its one instance is a struct of its own, boxed as the
            // primitives are.
            _ if tested == Ty::Unit
                || matches!(tested.kind(), TyKind::Obj(name, _) if name == krusty::types::wk::unit()) =>
            {
                let structure = self.runtime.unit_structure(self.module);
                self.code.ref_test(nullable, HeapType::Concrete(structure));
            }
            // Each array classifier is an object type of its own, so the test is its type's:
            // `UIntArray` is not an `IntArray`, though one wraps the other's storage.
            _ if tested.is_array() => {
                let (form, _) = self.array_form(tested)?;
                self.code
                    .ref_test(nullable, HeapType::Concrete(form.object));
            }
            _ => match (
                self.interface_of_type(tested),
                self.class_structure(tested)?,
            ) {
                (Some(interface), _) => self.interface_test(interface, nullable),
                (None, Some(structure)) => {
                    match self.library_class_with_builtin_instances(tested) {
                        // The class's own objects, or a builtin value recorded below it.
                        Some(classifier) => {
                            let value = self.local(REFERENCE);
                            self.code
                                .local_tee(value)
                                .ref_test(nullable, HeapType::Concrete(structure))
                                .local_get(value);
                            self.library_classifier_test(classifier, nullable);
                            self.code.op(OR32);
                        }
                        None => {
                            self.code.ref_test(nullable, HeapType::Concrete(structure));
                        }
                    }
                }
                (None, None) => match self.library_classifier_of_type(tested) {
                    Some(classifier) => self.library_classifier_test(classifier, nullable),
                    None => return self.cross_file_type_test(tested, nullable),
                },
            },
        }
        Ok(())
    }

    /// Replace the reference on the stack with whether it is an instance of `tested`, a class
    /// another file of the module declares: the answer of the entry that file realizes, which
    /// alone knows the class's layout. A null is an instance only of a nullable `tested`.
    fn cross_file_type_test(&mut self, tested: Ty, nullable: bool) -> Result<(), Unsupported> {
        let refused = || format!("a type test against `{}`", super::describe(tested));
        let classifier = tested.non_null().obj_internal().ok_or_else(refused)?;
        let entry = self
            .calls
            .instance(&krusty::backend::instance_links::InstanceEntry::TypeTest(
                classifier,
            ))
            .ok_or_else(refused)?;
        if !nullable {
            self.code.call(entry);
            return Ok(());
        }
        let value = self.local(REFERENCE);
        self.code
            .local_tee(value)
            .call(entry)
            .local_get(value)
            .ref_is_null()
            .op(OR32);
        Ok(())
    }

    /// `lhs == rhs` on objects: `lhs?.equals(rhs) ?: (rhs === null)`.
    pub(super) fn object_equality(&mut self, lhs: u32, rhs: u32) -> Result<(), Unsupported> {
        // The shared runtime dispatch begins only after both operands have run, left first.
        self.value(lhs, any())?;
        self.value(rhs, any())?;
        self.code.call(self.runtime.object_equals);
        Ok(())
    }

    /// Replace the object reference on the stack with its `toString()` slot's answer, or
    /// `"null"`. The caller has proven every object the reference can hold has a `toString`.
    pub(super) fn dispatch_to_string(&mut self) {
        let value = self.local(REFERENCE);
        self.code.local_set(value);
        let any_table = self.runtime.objects.any_table;
        let to_string = self.runtime.objects.any_slot_types[2];
        self.code
            .local_get(value)
            .ref_is_null()
            .if_(BlockType::Value(STRING));
        self.runtime.string_constant(
            self.module,
            &mut self.code,
            &"null".encode_utf16().collect::<Vec<_>>(),
        );
        self.code.else_().local_get(value).local_get(value);
        self.table_of_object();
        self.code
            .struct_get(any_table, AnyMember::ToString.slot())
            .call_ref(to_string)
            .end()
            .ref_as_non_null();
    }
}

/// A call through an interface member: its stub, and the parameters it takes after the receiver.
struct InterfaceCall {
    member: MemberRef,
    params: Vec<Ty>,
}

/// `kotlin.Any`, the type every class value is read as before its class is tested.
pub(super) fn any() -> Ty {
    Ty::obj_name(krusty::types::wk::any())
}

/// Push the default value of a `value` field.
fn default_value(code: &mut Code, value: ValType) {
    match value {
        ValType::I32 => code.i32_const(0),
        ValType::I64 => code.i64_const(0),
        ValType::F32 => code.f32_const(0.0),
        ValType::F64 => code.f64_const(0.0),
        ValType::Ref { .. } => code.ref_null(HeapType::None),
    };
}

/// Define the functions the file's classes need beyond their methods.
pub(super) fn define_class_functions(
    context: &FileContext<'_>,
    classes: &FileClasses,
    module: &mut Module,
    runtime: &mut Runtime,
) -> Result<(), Unsupported> {
    let ir = context.ir;
    for (id, class) in ir.classes.iter().enumerate() {
        let id = id as ClassId;
        let form = &classes.forms[id as usize];
        if let Some(constructor) = form.constructor {
            let mut parameters = vec![Ty::obj_name(class.fq_name)];
            parameters.extend(class.ctor_args.iter().map(|arg| arg.ty));
            let mut declared = krusty::fx_hash::HashMap::default();
            for &root in class
                .super_arg_prelude
                .iter()
                .chain(&class.super_args)
                .chain(class.init_body.iter())
            {
                declared.extend(ir.declared_value_slot_types(root));
            }
            let mut body = Body::new(context, module, runtime, &parameters, declared, Ty::Unit);
            body.scope = krusty::ir::IrEnclosure::Constructor {
                class: id,
                ordinal: 0,
            };
            body.enter_constructor(id)?;
            body.shared_cell_constructor_parameters(id, class.ctor_args.len())?;
            body.primary_constructor(id)?;
            let lowered = body.finish();
            let carriers = constructor_carriers(module, ir, id, &parameters)?;
            define(module, constructor, &carriers, lowered)?;
        }
        for (ordinal, &constructor) in form.secondaries.iter().enumerate() {
            let secondary = &class.secondary_ctors[ordinal];
            let mut parameters = vec![Ty::obj_name(class.fq_name)];
            parameters.extend(secondary.prefix_params.iter().copied());
            parameters.extend(secondary.params.iter().copied());
            let mut declared = krusty::fx_hash::HashMap::default();
            for &root in secondary
                .delegate_prelude
                .iter()
                .chain(&secondary.delegate_args)
                .chain(secondary.body.iter())
            {
                declared.extend(ir.declared_value_slot_types(root));
            }
            let mut body = Body::new(context, module, runtime, &parameters, declared, Ty::Unit);
            body.scope = krusty::ir::IrEnclosure::Constructor {
                class: id,
                ordinal: ordinal as u32 + 1,
            };
            body.enter_constructor(id)?;
            body.shared_cell_constructor_parameters(id, secondary.prefix_params.len())?;
            body.secondary_constructor(id, ordinal)?;
            let lowered = body.finish();
            let carriers = constructor_carriers(module, ir, id, &parameters)?;
            define(module, constructor, &carriers, lowered)?;
        }
        if let Some(singleton) = form.singleton {
            let constructor = match (form.constructor, class.ctor_args.is_empty()) {
                (Some(constructor), true) => constructor,
                _ => {
                    return Err(format!(
                        "an object declaration with constructor parameters (`{}`)",
                        class.fq_name()
                    ))
                }
            };
            let started = (!ir.reference.has_on(
                Quirk::WasmReentersSingletonConstruction,
                KotlincPlatform::WasmJs,
            ))
            .then(|| module.global(ValType::I32));
            let mut body = Body::new(
                context,
                module,
                runtime,
                &[],
                krusty::fx_hash::HashMap::default(),
                Ty::Unit,
            );
            // A companion's getter is its owner's initialization: the owner's superclasses
            // initialize first, then the companion's own superclasses, then the companion. The
            // owner itself is in progress here, so the companion's chain does not re-enter it.
            let owner = class
                .is_companion
                .then(|| {
                    ir.classes
                        .iter()
                        .position(|owner| owner.companion_class == Some(class.fq_name_id()))
                })
                .flatten()
                .map(|owner| owner as ClassId);
            if let Some(owner) = owner {
                body.check_failed_class_initialization(owner)?;
                body.return_current_companion_during_statics(owner, singleton.global);
            }
            // A direct use of an enum's companion first runs the enum's guarded initializer.
            // That initializer reaches this getter again after constructing the constants.
            let activation_owner = match owner {
                Some(owner) if body.run_enum_initializer(owner)? => None,
                owner => owner,
            };
            // A recursive getter returns the same slot. Mark activation before it can call a
            // superclass or superinterface, while that slot is still unpublished.
            if let Some(started) = started {
                body.code
                    .global_get(started)
                    .op(EQZ32)
                    .if_(BlockType::Empty);
                body.code.i32_const(1).global_set(started);
            } else {
                body.code
                    .global_get(singleton.global)
                    .ref_is_null()
                    .if_(BlockType::Empty);
            }
            body.guard_class_initialization(owner, Some(singleton.global), |body| {
                for activated in activation_owner.into_iter().chain([id]) {
                    body.activate_class_fully(activated, activation_owner)?;
                }
                body.allocate(id)?;
                body.code
                    .global_set(singleton.global)
                    .global_get(singleton.global)
                    .call(constructor);
                if let Some(owner) = activation_owner {
                    body.initialize_statics_after_companion_of(owner)?;
                }
                Ok(())
            })?;
            body.code.end().global_get(singleton.global);
            let (code, locals) = body.finish();
            let ty = module.func_type(Vec::new(), vec![REFERENCE]);
            module.define(singleton.getter, Function { ty, locals, code });
        }
    }
    for &(accessor, function, ty) in &classes.accessors {
        let Accessor {
            class,
            field,
            setter,
        } = accessor;
        let structure = classes.structure(class);
        let index = classes.field(class, field);
        let mut code = Code::default();
        code.local_get(0)
            .ref_cast(false, HeapType::Concrete(structure));
        if setter {
            code.local_get(1).struct_set(structure, index);
        } else {
            code.struct_get(structure, index);
            if super::super::classes::is_unit_field(context.ir, class, field) {
                code.drop_();
            }
        }
        module.define(
            function,
            Function {
                ty,
                locals: Vec::new(),
                code,
            },
        );
    }
    annotation_members::define_annotation_members(context, classes, module, runtime)?;
    override_bridges::define_override_bridges(context, classes, module, runtime)
}

/// Define the program-wide entries reserved for ordinary member properties of this source file.
/// A using file calls only these indices; this defining file alone knows the class layout and
/// realizes the property through its virtual slot, declared accessor or exact backing field.
pub(super) fn define_module_property_functions(
    context: &FileContext<'_>,
    classes: &FileClasses,
    definitions: &[MemberPropertyDefinition],
    module: &mut Module,
    runtime: &mut Runtime,
) -> Result<(), Unsupported> {
    for definition in definitions {
        let layout = context
            .ir
            .local_property_layouts
            .get(&definition.property)
            .ok_or_else(|| "a module member property with no local layout".to_string())?;
        if !definition.entry.parameters.is_empty() {
            super::accessor_property_entries::define_receiver_member(
                context, classes, definition, layout, module, runtime,
            )?;
            continue;
        }
        let IrLocalPropertyLayout::Member {
            class,
            owner,
            property,
            ty,
            mutable,
            context_parameters,
            ..
        } = layout
        else {
            return Err("a module member property with a non-member layout".to_string());
        };
        if !context_parameters.is_empty()
            || *owner != definition.entry.owner
            || *ty != definition.entry.ty
            || *mutable != definition.entry.setter.is_some()
        {
            return Err("a module member property entry disagrees with its local layout".into());
        }
        if context
            .ir
            .classes
            .get(*class as usize)
            .and_then(|class| class.properties.get(*property as usize))
            .is_none()
        {
            return Err("a module member property with an invalid class index".to_string());
        }

        let value = carrier(definition.entry.ty)?;
        let getter_ty = module.func_type(vec![REFERENCE], value.into_iter().collect());
        let mut getter = Code::default();
        let locals = emit_module_property_getter(
            context,
            classes,
            module,
            runtime,
            *class,
            *property,
            &mut getter,
        )?;
        module.define(
            definition.entry.getter,
            Function {
                ty: getter_ty,
                locals,
                code: getter,
            },
        );

        if let Some(setter) = definition.entry.setter {
            let value = value
                .ok_or_else(|| "a mutable module member property with no Wasm value".to_string())?;
            let setter_ty = module.func_type(vec![REFERENCE, value], Vec::new());
            let mut body = Code::default();
            let locals = emit_module_property_setter(
                context, classes, module, runtime, *class, *property, &mut body,
            )?;
            module.define(
                setter,
                Function {
                    ty: setter_ty,
                    locals,
                    code: body,
                },
            );
        }
    }
    Ok(())
}

/// Emit the body of a module member property's getter entry; returns the locals it declares
/// after the receiver parameter.
fn emit_module_property_getter(
    context: &FileContext<'_>,
    classes: &FileClasses,
    module: &mut Module,
    runtime: &mut Runtime,
    class: ClassId,
    property: u32,
    code: &mut Code,
) -> Result<Vec<ValType>, Unsupported> {
    let declaration = &context.ir.classes[class as usize].properties[property as usize];
    let access = member_property_access(
        context.ir,
        class,
        property as usize,
        AccessorRole::Getter,
        |key| classes.tables.slot(class, key),
    );
    if let Some(MemberPropertyAccess::Dispatch(slot)) = access {
        code.local_get(0);
        emit_module_property_dispatch(classes, runtime, class, slot, code)?;
        return Ok(Vec::new());
    }
    if let Some(MemberPropertyAccess::Accessor(getter)) = access {
        let function = context
            .functions
            .get(getter as usize)
            .copied()
            .flatten()
            .ok_or_else(|| "a module property getter with no emitted function".to_string())?;
        code.local_get(0).call(function);
        return Ok(Vec::new());
    }
    let public_ty = declaration.ty;
    let storage = declaration
        .storage_ty
        .filter(|storage| *storage != public_ty);
    let Some(MemberPropertyAccess::Field(field)) = access else {
        return Err("a module property with neither storage nor a getter".to_string());
    };
    let structure = classes.structure(class);
    code.local_get(0)
        .ref_cast(false, HeapType::Concrete(structure))
        .struct_get(structure, classes.field(class, field));
    let Some(storage) = storage else {
        if public_ty == Ty::Unit {
            code.drop_();
        }
        return Ok(Vec::new());
    };
    let stored = if storage == Ty::Unit {
        Ty::nullable(Ty::Unit)
    } else {
        storage
    };
    // The field load leaves the storage carrier. The entry answers the public type.
    let receiver = Ty::obj_name(context.ir.classes[class as usize].fq_name);
    coerce_property_entry(
        context,
        module,
        runtime,
        &[receiver],
        code,
        stored,
        public_ty,
    )
}

fn emit_module_property_setter(
    context: &FileContext<'_>,
    classes: &FileClasses,
    module: &mut Module,
    runtime: &mut Runtime,
    class: ClassId,
    property: u32,
    code: &mut Code,
) -> Result<Vec<ValType>, Unsupported> {
    let declaration = &context.ir.classes[class as usize].properties[property as usize];
    let access = member_property_access(
        context.ir,
        class,
        property as usize,
        AccessorRole::Setter,
        |key| classes.tables.slot(class, key),
    );
    if let Some(MemberPropertyAccess::Dispatch(slot)) = access {
        code.local_get(0).local_get(1);
        emit_module_property_dispatch(classes, runtime, class, slot, code)?;
        return Ok(Vec::new());
    }
    if let Some(MemberPropertyAccess::Accessor(setter)) = access {
        let function = context
            .functions
            .get(setter as usize)
            .copied()
            .flatten()
            .ok_or_else(|| "a module property setter with no emitted function".to_string())?;
        code.local_get(0).local_get(1).call(function);
        return Ok(Vec::new());
    }
    let public_ty = declaration.ty;
    let storage = declaration
        .storage_ty
        .filter(|storage| *storage != public_ty);
    let Some(MemberPropertyAccess::Field(field)) = access else {
        return Err("a module property with neither storage nor a setter".to_string());
    };
    let structure = classes.structure(class);
    let field_index = classes.field(class, field);
    code.local_get(0)
        .ref_cast(false, HeapType::Concrete(structure))
        .local_get(1);
    let locals = if let Some(storage) = storage {
        // The argument is the public type. The field stores `storage`.
        let receiver = Ty::obj_name(context.ir.classes[class as usize].fq_name);
        coerce_property_entry(
            context,
            module,
            runtime,
            &[receiver, public_ty],
            code,
            public_ty,
            storage,
        )?
    } else {
        Vec::new()
    };
    code.struct_set(structure, field_index);
    Ok(locals)
}

/// The value on `code`'s stack has type `from`. Leave it as `to` by `coerce_emitted_value`, the
/// conversion a same-file property access already uses. `parameters` are this entry's, so a
/// scratch local is numbered after them.
fn coerce_property_entry(
    context: &FileContext<'_>,
    module: &mut Module,
    runtime: &mut Runtime,
    parameters: &[Ty],
    code: &mut Code,
    from: Ty,
    to: Ty,
) -> Result<Vec<ValType>, Unsupported> {
    let mut body = Body::new(
        context,
        module,
        runtime,
        parameters,
        krusty::fx_hash::HashMap::default(),
        to,
    );
    body.code = std::mem::take(code);
    body.coerce_emitted_value(from, to)?;
    let (coerced, locals) = body.finish();
    *code = coerced;
    Ok(locals)
}

/// Append the table reference and indirect call after the wrapper's receiver and value operands.
pub(super) fn emit_module_property_dispatch(
    classes: &FileClasses,
    runtime: &Runtime,
    class: ClassId,
    slot: u32,
    code: &mut Code,
) -> Result<(), Unsupported> {
    let ty = classes
        .slot_type(class, slot)
        .ok_or_else(|| "a module property slot with no signature".to_string())?;
    let table_type = classes.forms[class as usize]
        .table_type
        .ok_or_else(|| "a module property slot of a class with no table".to_string())?;
    let object = runtime.objects.object;
    code.local_get(0)
        .ref_cast(false, HeapType::Concrete(object))
        .struct_get(object, 0)
        .ref_cast(false, HeapType::Concrete(table_type))
        .struct_get(table_type, slot_field(slot))
        .call_ref(ty);
    Ok(())
}

/// Wasm carriers of a constructor's parameters. Index 0 is `this`; each later entry is the
/// constructor argument at that position, a cell when the argument fills a shared capture.
fn constructor_carriers(
    module: &mut Module,
    ir: &IrFile,
    class: ClassId,
    parameters: &[Ty],
) -> Result<Vec<ValType>, Unsupported> {
    let mut carriers = Vec::with_capacity(parameters.len());
    for (index, parameter) in parameters.iter().enumerate() {
        let value = if index == 0 {
            carrier(*parameter)?.ok_or("a `Unit` constructor parameter")?
        } else {
            super::super::classes::constructor_argument_carrier(
                module,
                ir,
                class,
                index - 1,
                *parameter,
            )?
        };
        carriers.push(value);
    }
    Ok(carriers)
}

/// Define `function`, taking `parameters` and answering nothing, as `(code, locals)`.
fn define(
    module: &mut Module,
    function: u32,
    parameters: &[ValType],
    (code, locals): (Code, Vec<ValType>),
) -> Result<(), Unsupported> {
    let ty = module.func_type(parameters.to_vec(), Vec::new());
    module.define(function, Function { ty, locals, code });
    Ok(())
}

impl Body<'_> {
    fn finish(self) -> (Code, Vec<ValType>) {
        (self.code, self.locals)
    }

    /// The constructor a delegation to `class`'s constructor `ordinal` (0 for the primary) reaches,
    /// and the parameters it takes. Lowering records that ordinal, including when the selected
    /// constructor is a secondary of a class that has no primary.
    fn constructor_of(&self, class: ClassId, ordinal: u32) -> Result<(u32, Vec<Ty>), Unsupported> {
        let declaration = &self.ir.classes[class as usize];
        let form = &self.file_classes()?.forms[class as usize];
        if ordinal == 0 {
            let Some(constructor) = form.constructor else {
                return Err(format!(
                    "a delegation to a primary constructor `{}` lacks",
                    declaration.fq_name()
                ));
            };
            return Ok((
                constructor,
                declaration.ctor_args.iter().map(|arg| arg.ty).collect(),
            ));
        }
        let index = ordinal as usize - 1;
        let secondary = declaration
            .secondary_ctors
            .get(index)
            .ok_or("a delegation to an unknown constructor")?;
        let mut params = secondary.prefix_params.clone();
        params.extend(secondary.params.iter().copied());
        Ok((form.secondaries[index], params))
    }

    /// The constructor `ordinal` of the superclass of `class` an earlier file laid out, and the
    /// parameters it takes.
    fn laid_out_constructor(
        &mut self,
        class: ClassId,
        ordinal: u32,
        external: Option<&krusty::ir::IrExternalConstructorTarget>,
        selected_frame: &[Ty],
    ) -> Result<(u32, Vec<Ty>), Unsupported> {
        if let Some(target) = external {
            let (external, default_entry) = (target.declaration, target.default_entry);
            let parent = self.ir.classes[class as usize].superclass;
            let fact = self
                .callables
                .callable(external)
                .ok_or("a selected superclass initializer without its frozen declaration")?;
            if !fact.is_constructor()
                || fact.declaration_owner
                    != Some(krusty::types::SemanticCallableOwner::Classifier(parent))
            {
                return Err(
                    "a selected superclass initializer with a different constructor owner".into(),
                );
            }
            let identity = fact
                .dependency_callable
                .as_ref()
                .ok_or("a selected superclass initializer without its canonical identity")?;
            let (owner, function, signature) = self
                .laid_out_classes
                .published_initializer(identity, default_entry, self.module)?
                .ok_or("a selected superclass initializer without its published constructor")?;
            if self
                .classifiers
                .classifier(parent)
                .and_then(|fact| fact.klib_identity.clone())
                .as_ref()
                != Some(owner)
            {
                return Err(
                    "a selected superclass initializer with a different producer class".into(),
                );
            }
            let mut parameters = fact
                .declared_params
                .as_deref()
                .unwrap_or(&fact.params)
                .to_vec();
            // A default-argument entry takes the constructor's whole frame, then one `Int` mask
            // word per 32 of its parameters.
            if default_entry {
                let masks = krusty::backend::default_arguments::mask_words(parameters.len());
                parameters.extend(std::iter::repeat_n(Ty::Int, masks));
            }
            // The enclosing instance of an inner superclass leads the frame, ahead of the declared
            // parameters; the delegation selects it with them.
            let enclosing = selected_frame
                .get(..target.prefix as usize)
                .ok_or("a selected superclass initializer without its enclosing instance")?;
            parameters.splice(0..0, enclosing.iter().copied());
            if !super::super::laid_out_classes::constructor_frame_matches(
                self.module,
                &parameters,
                signature,
            ) {
                return Err(
                    "a selected superclass initializer differing from its defined producer frame"
                        .into(),
                );
            }
            return Ok((function, parameters));
        }
        self.file_classes()?
            .laid_out_superclass(class)
            .and_then(|superclass| superclass.constructors.get(ordinal as usize))
            .cloned()
            .flatten()
            .ok_or_else(|| {
                format!(
                    "a delegation to a constructor the superclass of another file lacks (`{}`)",
                    self.ir.classes[class as usize].fq_name()
                )
            })
    }

    /// Call `constructor`, taking `params`, on `this` with the first `forwarded` parameters of
    /// this constructor and then `args`.
    fn delegate(
        &mut self,
        constructor: u32,
        params: &[Ty],
        forwarded: usize,
        args: &[u32],
        holders: &[Option<Ty>],
    ) -> Result<(), Unsupported> {
        if params.len() != forwarded + args.len() {
            return Err("a constructor delegation of a different arity".to_string());
        }
        self.code.local_get(0);
        for parameter in 1..=forwarded {
            self.code
                .local_get(u32::try_from(parameter).expect("too many parameters"));
        }
        for (index, (arg, param)) in args.iter().zip(&params[forwarded..]).enumerate() {
            match holders.get(index).copied().flatten() {
                Some(element) => self.pass_shared_capture(*arg, element)?,
                None => self.argument(*arg, *param)?,
            }
        }
        self.code.call(constructor);
        Ok(())
    }

    fn primary_constructor(&mut self, class: ClassId) -> Result<(), Unsupported> {
        let declaration = self.ir.classes[class as usize].clone();
        let name = declaration.fq_name();
        if self
            .ir
            .super_constructor_default_arguments
            .get(&declaration.fq_name_id())
            .is_some_and(|omitted| !omitted.is_empty())
        {
            return Err(format!(
                "a superclass constructor call with omitted arguments (`{name}`)"
            ));
        }
        // Construction already initialized this class and its superclasses. Asking again is
        // idempotent, and a constructor reached from its own companion still finds the instance
        // the getter published before that companion's constructor. An enum's companion is
        // created after its constants, not from a constructor.
        self.initialize_own_companion(class)?;
        for &statement in &declaration.super_arg_prelude {
            self.statement(statement)?;
        }
        // These exact parameter-to-field pairs are semantic constructor-order metadata. In
        // particular, an inner class must expose its enclosing instance before a superclass
        // constructor can call an override which reads it.
        let structure = self.file_classes()?.structure(class);
        for &(parameter, field) in &declaration.pre_super_param_fields {
            let argument = declaration
                .ctor_args
                .get(parameter as usize)
                .ok_or_else(|| format!("a pre-super store from an unknown parameter (`{name}`)"))?;
            let stored = declaration
                .fields
                .get(field as usize)
                .ok_or_else(|| format!("a pre-super store to an unknown field (`{name}`)"))?;
            if argument.field_index != Some(field) || carrier(argument.ty)? != carrier(stored.ty)? {
                return Err(format!(
                    "a pre-super constructor parameter stored at another field (`{name}`)"
                ));
            }
            let slot = self.file_classes()?.field(class, field);
            self.code
                .local_get(0)
                .ref_cast(false, HeapType::Concrete(structure))
                .local_get(parameter + 1)
                .struct_set(structure, slot);
        }
        match self.file_classes()?.tables.table(class).superclass {
            Some(parent) => {
                let (constructor, params) =
                    self.constructor_of(parent, declaration.super_ctor.ordinal)?;
                let holders = (0..declaration.super_args.len() as u32)
                    .map(|index| {
                        let edge = (class, index);
                        self.ir.shared_super_capture_parameters.get(&edge).copied()
                    })
                    .collect::<Vec<_>>();
                self.delegate(constructor, &params, 0, &declaration.super_args, &holders)?;
            }
            None if self.file_classes()?.laid_out_superclass(class).is_some() => {
                let (constructor, params) = self.laid_out_constructor(
                    class,
                    declaration.super_ctor.ordinal,
                    self.ir
                        .external_super_constructors
                        .get(&declaration.fq_name_id()),
                    &declaration.super_ctor_params,
                )?;
                self.delegate(constructor, &params, 0, &declaration.super_args, &[])?;
            }
            None if self.file_classes()?.exception_base(class).is_some() => {
                self.exception_delegation(
                    &name,
                    self.ir
                        .external_super_constructors
                        .get(&declaration.fq_name_id())
                        .map(|edge| edge.declaration),
                    &declaration.super_args,
                )?;
            }
            None if !declaration.super_args.is_empty() => {
                return Err(format!("a superclass constructor call (`{name}`)"));
            }
            None => {}
        }
        if !declaration.explicit_param_stores {
            let mut next_field = 0;
            for (index, argument) in declaration.ctor_args.iter().enumerate() {
                if !argument.is_field {
                    continue;
                }
                let field = argument.field_index.unwrap_or(next_field);
                next_field = field + 1;
                if declaration
                    .pre_super_param_fields
                    .contains(&(index as u32, field))
                {
                    continue;
                }
                if carrier(argument.ty)? != carrier(declaration.fields[field as usize].ty)? {
                    return Err(format!(
                        "a constructor parameter stored at another type (`{name}`)"
                    ));
                }
                let slot = self.file_classes()?.field(class, field);
                self.code
                    .local_get(0)
                    .ref_cast(false, HeapType::Concrete(structure))
                    .local_get(index as u32 + 1)
                    .struct_set(structure, slot);
            }
        }
        if let Some(init) = declaration.init_body {
            self.statement(init)?;
        }
        Ok(())
    }

    /// A delegation to a runtime exception class's constructor, which this module has no body
    /// for: the message and cause it stores are written into the object's exception fields, in
    /// the place and order the call would run. `selected` is the constructor the checker selected
    /// for the delegation, whose own authenticated parameters say what `args` supply.
    fn exception_delegation(
        &mut self,
        name: &str,
        selected: Option<krusty::fir::ExternalCallableId>,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let operands = selected
            .and_then(|target| self.callables.callable(target))
            .and_then(super::exceptions::ThrowableOperands::of)
            .ok_or_else(|| {
                format!(
                    "a delegation to a runtime exception constructor it did not select (`{name}`)"
                )
            })?;
        let (message_local, cause_local) = self.throwable_fields(operands, args)?;
        self.runtime
            .exceptions
            .store_base(&mut self.code, 0, message_local, cause_local);
        Ok(())
    }

    fn secondary_constructor(&mut self, class: ClassId, ordinal: usize) -> Result<(), Unsupported> {
        let declaration = &self.ir.classes[class as usize];
        let name = declaration.fq_name();
        let secondary = declaration.secondary_ctors[ordinal].clone();
        if !secondary.default_parameters.is_empty() {
            return Err(format!(
                "a constructor delegating with omitted arguments (`{name}`)"
            ));
        }
        // A delegation argument may use the companion before the primary constructor runs.
        // The getter is idempotent, including when construction already initialized it.
        self.initialize_own_companion(class)?;
        for &statement in &secondary.delegate_prelude {
            self.statement(statement)?;
        }
        match &secondary.delegate {
            // A `this(…)` passes on the prefix every constructor of the class takes.
            CtorDelegateTarget::This { target, .. } => {
                let (constructor, params) = self.constructor_of(class, target.ordinal)?;
                let forwarded = secondary.prefix_params.len();
                let args = &secondary.delegate_args;
                self.delegate(constructor, &params, forwarded, args, &[])?;
            }
            CtorDelegateTarget::Super { target, .. } => {
                match self.file_classes()?.tables.table(class).superclass {
                    Some(parent) => {
                        let (constructor, params) = self.constructor_of(parent, target.ordinal)?;
                        let holders = (0..secondary.delegate_args.len() as u32)
                            .map(|index| {
                                let edge = (class, ordinal as u32, index);
                                self.ir
                                    .shared_secondary_super_capture_parameters
                                    .get(&edge)
                                    .copied()
                            })
                            .collect::<Vec<_>>();
                        let args = &secondary.delegate_args;
                        self.delegate(constructor, &params, 0, args, &holders)?;
                    }
                    None if self.file_classes()?.laid_out_superclass(class).is_some() => {
                        let (constructor, params) = self.laid_out_constructor(
                            class,
                            target.ordinal,
                            self.ir.external_secondary_super_constructors.get(&(
                                declaration.fq_name_id(),
                                u32::try_from(ordinal).expect("a constructor ordinal fits u32"),
                            )),
                            match &secondary.delegate {
                                CtorDelegateTarget::Super { target_params, .. } => target_params,
                                _ => &[],
                            },
                        )?;
                        self.delegate(constructor, &params, 0, &secondary.delegate_args, &[])?;
                    }
                    None if self.file_classes()?.exception_base(class).is_some() => {
                        self.exception_delegation(
                            &name,
                            self.ir
                                .external_secondary_super_constructors
                                .get(&(
                                    declaration.fq_name_id(),
                                    u32::try_from(ordinal).expect("a constructor ordinal fits u32"),
                                ))
                                .map(|edge| edge.declaration),
                            &secondary.delegate_args,
                        )?;
                    }
                    None if !secondary.delegate_args.is_empty() => {
                        return Err(format!("a superclass constructor call (`{name}`)"));
                    }
                    None => {}
                }
            }
            // The `$Enum` fields are filled where the constant is allocated, so there is no base
            // constructor to call.
            CtorDelegateTarget::ImplicitEnumBase => {}
        }
        if let Some(body) = secondary.body {
            self.statement(body)?;
        }
        Ok(())
    }

    /// Initialize a superclass declared in another module through the activation its laid-out
    /// record holds. A superclass with no record has nothing to initialize.
    pub(super) fn activate_dependency_superclass(
        &mut self,
        superclass: TypeName,
    ) -> Result<(), Unsupported> {
        let activation = self
            .laid_out_classes
            .get(superclass)
            .map(|record| record.activation.clone())
            .unwrap_or_default();
        for function in activation {
            self.code.call(function);
        }
        Ok(())
    }

    /// Initialize `class`'s companion when its recorded activation does: a constructor reaches
    /// it again, idempotently, for code that uses the companion before construction finishes.
    fn initialize_own_companion(&mut self, class: ClassId) -> Result<(), Unsupported> {
        let declaration = &self.ir.classes[class as usize];
        let step = krusty::ir::IrClassActivationStep::Companion(declaration.fq_name);
        let wasm = &declaration.activation.wasm;
        // A class whose construction initializes nothing (a value class of a release that never
        // initializes its companion by construction) has no companion to reach here.
        if declaration.activation.steps.contains(&step)
            && (wasm.before_arguments.contains(&step) || wasm.on_constructor_entry.contains(&step))
        {
            self.initialize_companion(class)?;
        }
        Ok(())
    }

    /// Run the typed initializer of `class`'s companion. The getter's result is unused:
    /// construction needs the initialization, not the instance.
    pub(super) fn initialize_companion(&mut self, class: ClassId) -> Result<(), Unsupported> {
        let declaration = &self.ir.classes[class as usize];
        let companion = declaration.companion_class.ok_or_else(|| {
            format!(
                "a companion step of `{}`, which has none",
                declaration.fq_name()
            )
        })?;
        self.singleton(companion)?;
        self.code.drop_();
        Ok(())
    }
}

/// A `kotlin.Any` member of a base the runtime owns, as a `super` call reaches it.
#[derive(Clone, Copy)]
struct RuntimeBaseMember {
    member: AnyMember,
    /// The base is a runtime exception class, whose `toString` is `kotlin.Throwable`'s.
    throwable: bool,
}
