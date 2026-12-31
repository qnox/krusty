//! Creating and calling function values (see `crate::function_values`).
//!
//! Each site that creates one, a lambda or a callable reference, gets its own struct, holding the
//! captures after the dispatch table, its own table and the entry that table names. The entry
//! unpacks the captures, converts each argument from the reference the caller handed over to the
//! type the body declares, calls the body and hands its result back as a reference.

use super::*;
use crate::callable_references::{AccessorShape, PropertyAccess};
use crate::encode::{CompositeType, SubType};
use crate::function_value_names;
use crate::objects::immutable;

/// Whether the dependency call `expression` is, by its checked selection, the invocation of a
/// function value: its declaration or its call edge carries the Kotlin function invocation role.
/// An object of a `fun interface` extending a function type is invoked through the protocol a
/// lambda is, so the call needs no dependency entry of its own.
pub(in crate::codegen) fn is_function_value_invocation(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    expression: u32,
) -> bool {
    let IrExpr::Call {
        callee,
        dispatch_receiver: Some(_),
        ..
    } = ir.expr(expression)
    else {
        return false;
    };
    let Callee::External {
        target, defaults, ..
    } = &**callee
    else {
        return false;
    };
    defaults.is_empty()
        && ir
            .semantic_call_roles
            .get(&expression)
            .copied()
            .or_else(|| callables.callable(*target)?.semantic_role)
            == Some(krusty::types::SemanticCallRole::KotlinFunctionInvoke)
}

/// The class of a new function value, the entry its table names and how many operands that entry
/// takes after the value itself.
pub(super) struct FunctionValueClass {
    pub(super) class: crate::interface_dispatch::ClassRef,
    pub(super) entry: u32,
    pub(super) arity: usize,
    pub(super) captures: CaptureLayout,
}

/// Where a function value's struct holds its captures, which another entry over the same value
/// unpacks the same way.
#[derive(Clone)]
pub(super) struct CaptureLayout {
    structure: u32,
    first: u32,
    carriers: Vec<ValType>,
}

/// What `==` on a function value compares.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FunctionEquality {
    /// A lambda is equal only to itself.
    Identity,
    /// The checked declaration/adaptation kind, the semantic receiver's capture slot, and how many
    /// leading captures are values bound for the declaration's context parameters.
    Declaration {
        kind: i32,
        receiver: Option<usize>,
        contexts: usize,
    },
}

impl Body<'_> {
    /// A new function value, created by the expression `site`, whose body is `function`, carrying
    /// `captures` as its leading arguments. With `sam`, the value is also an instance of that
    /// `fun interface`, whose member it implements. Answers the class the value is an instance of
    /// and the entry its table names.
    pub(super) fn function_value(
        &mut self,
        site: u32,
        function: FunId,
        captures: &[u32],
        equality: FunctionEquality,
        sam: Option<&krusty::ir::IrSamTarget>,
    ) -> Result<FunctionValueClass, Unsupported> {
        let instance = self.type_of(site)?;
        let declaration = self
            .ir
            .functions
            .get(function as usize)
            .ok_or("a function value with an invalid body identity")?;
        if declaration.dispatch_receiver.is_some() {
            return Err("a function value whose body is a member".into());
        }
        let params = declaration.params.clone();
        let own = params
            .get(captures.len()..)
            .ok_or("a function value capturing more than its body takes")?
            .to_vec();
        if self
            .ir
            .shared_capture_parameters
            .keys()
            .any(|&(owner, parameter)| owner == function && parameter as usize >= captures.len())
        {
            return Err("a function value with a shared parameter outside its captures".into());
        }
        let shape = self.runtime.function_shape(self.module, own.len());

        let mut fields = vec![
            immutable(ValType::reference(self.runtime.objects.any_table)),
            immutable(ValType::I32),
        ];
        let (parent, first_capture) = match equality {
            FunctionEquality::Identity => {
                (self.runtime.identity.object, crate::identity::PREFIX_FIELDS)
            }
            FunctionEquality::Declaration {
                receiver, contexts, ..
            } => {
                if receiver.is_some_and(|slot| slot >= captures.len()) || contexts > captures.len()
                {
                    return Err("a callable reference with an invalid bound receiver slot".into());
                }
                fields.push(immutable(ValType::I32));
                fields.push(immutable(REFERENCE));
                fields.push(immutable(ValType::nullable(
                    self.runtime.callable_references.contexts,
                )));
                (
                    self.runtime.callable_references.object,
                    crate::callable_references::PREFIX_FIELDS,
                )
            }
        };
        let mut captured_types = Vec::with_capacity(captures.len());
        for parameter in 0..captures.len() {
            let value = parameter_carrier(self.module, self.ir, function, parameter as u32)?;
            captured_types.push(value);
            fields.push(immutable(value));
        }
        let structure = self.module.subtype(SubType {
            composite: CompositeType::Struct(fields),
            supertype: Some(parent),
            open: false,
        });

        let layout = CaptureLayout {
            structure,
            first: first_capture,
            carriers: captured_types.clone(),
        };
        let invoke = self.function_value_entry(function, &layout)?;

        let [_, _, to_string_ty] = self.runtime.objects.any_slot_types;
        let equals = match equality {
            FunctionEquality::Identity => self.runtime.objects.identity_equals,
            FunctionEquality::Declaration { .. } => self.runtime.callable_references.equals,
        };
        let hash_code = match equality {
            FunctionEquality::Identity => self.runtime.identity.hash_code,
            FunctionEquality::Declaration { .. } => self.runtime.callable_references.hash_code,
        };
        let named_shape = function_value_names::named_shape(self.ir.expr(site), instance);
        let to_string = match named_shape {
            Some(shape) => {
                let codes: Vec<String> = params[..captures.len()]
                    .iter()
                    .enumerate()
                    .map(|(parameter, &ty)| {
                        let shared = self
                            .ir
                            .shared_capture_parameters
                            .contains_key(&(function, parameter as u32));
                        function_value_names::capture_code(ty, shared, self.classifiers)
                    })
                    .collect();
                let name = function_value_names::class_name(shape, &codes);
                self.runtime.function_value_to_string(self.module, &name)
            }
            None => {
                let enclosing_class = match self.scope {
                    krusty::ir::IrEnclosure::Function(function) => self.ir.functions
                        [function as usize]
                        .dispatch_receiver
                        .and_then(|owner| self.ir.class_id_by_name(owner)),
                    krusty::ir::IrEnclosure::Constructor { class, .. }
                    | krusty::ir::IrEnclosure::DefaultConstructor { class, .. }
                    | krusty::ir::IrEnclosure::ClassInitializer(class)
                    | krusty::ir::IrEnclosure::Classifier(class) => Some(class),
                    krusty::ir::IrEnclosure::File
                    | krusty::ir::IrEnclosure::DefaultFunction(_)
                    | krusty::ir::IrEnclosure::Lambda(_)
                    | krusty::ir::IrEnclosure::PropertyAccessor { .. }
                    | krusty::ir::IrEnclosure::VersionWrapper { .. } => None,
                };
                match (
                    function_value_names::sam_class_name(self.ir, site, enclosing_class),
                    self.property_reference_text(site),
                ) {
                    (Some(name), _) => self.runtime.function_value_to_string(self.module, &name),
                    (None, Some(text)) => self.runtime.constant_to_string(self.module, &text),
                    // kotlinc-wasm names this value's class otherwise, or prints it otherwise.
                    (None, None) => self.runtime.objects.trap(self.module, to_string_ty),
                }
            }
        };
        let callable = sam.is_none_or(|target| {
            classifier_and_supertypes(self.classifiers, target.classifier)
                .into_iter()
                .any(|classifier| self.function_arity(Ty::obj_name(classifier)) == Some(own.len()))
        });
        let suspend = sam.map_or_else(
            || self.ir.suspend_funs.contains(&function),
            |target| {
                classifier_and_supertypes(self.classifiers, target.classifier)
                    .into_iter()
                    .any(|classifier| self.is_suspend_function_type(Ty::obj_name(classifier)))
            },
        );
        let objects = &mut self.runtime.objects;
        let (class, itable) =
            objects
                .interfaces
                .class(self.module, objects.itable, vec![structure]);
        if callable {
            objects
                .interfaces
                .function_instance_of(class, own.len(), suspend);
            objects
                .interfaces
                .implement(class, shape.protocol, invoke)?;
        }
        // A value of a classifier type (`KProperty0<Int>`) is an instance of every classifier
        // above it, whose members it implements with nothing yet.
        if let Some(TyKind::Obj(classifier, _)) = instance.map(|ty| ty.non_null().kind()) {
            for supertype in classifier_and_supertypes(self.classifiers, classifier) {
                self.runtime
                    .objects
                    .interfaces
                    .instance_of(class, supertype);
            }
        }
        if let Some(target) = sam {
            self.implement_sam(class, invoke, target)?;
        }
        let mut init = Code::default();
        for function in [equals, hash_code, to_string] {
            self.module.reference_function(function);
            init.ref_func(function);
        }
        self.module.reference_function(invoke);
        init.global_get(itable);
        // A function value is no class a literal names: reading its class traps.
        self.runtime.objects.push_type_info(&mut init, None);
        init.ref_func(invoke).struct_new(shape.table);
        let table = self
            .module
            .constant_global(ValType::reference(shape.table), init);

        // Ordinary captures precede the bound receiver. Save each once so equality metadata
        // and the adapter's physical receiver reuse the same evaluated value.
        let mut saved = Vec::with_capacity(captures.len());
        for (parameter, &capture) in captures.iter().enumerate() {
            let local = self.local(captured_types[parameter]);
            self.function_argument(function, parameter as u32, capture)?;
            self.code.local_set(local);
            saved.push(local);
        }
        // A nullable conversion of a function value stays null: only a present function is
        // wrapped, as the interface's own `null` is the conversion's answer for no function.
        let wraps_nullable =
            sam.is_some_and(|target| target.nullable && target.wraps_function_value);
        if wraps_nullable {
            // A nullable conversion wraps exactly the one function reference it converts.
            let [ValType::Ref { .. }] = captured_types.as_slice() else {
                return Err(
                    "a nullable function-value conversion that does not capture its one function"
                        .into(),
                );
            };
            self.code
                .local_get(saved[0])
                .ref_is_null()
                .if_(BlockType::Value(REFERENCE))
                .ref_null(HeapType::None)
                .else_();
        }
        self.code.global_get(table);
        match equality {
            FunctionEquality::Identity => {
                self.code.call(self.runtime.identity.allocate);
            }
            FunctionEquality::Declaration {
                kind,
                receiver,
                contexts,
            } => {
                self.code
                    .call(self.runtime.identity.allocate)
                    .i32_const(kind);
                if let Some(slot) = receiver {
                    self.code.local_get(saved[slot]);
                    self.coerce_emitted_value(
                        params[slot],
                        Ty::obj_name(krusty::types::wk::any()),
                    )?;
                } else {
                    self.code.ref_null(HeapType::None);
                }
                if contexts == 0 {
                    self.code.ref_null(HeapType::Concrete(
                        self.runtime.callable_references.contexts,
                    ));
                } else {
                    for slot in 0..contexts {
                        self.code.local_get(saved[slot]);
                        self.coerce_emitted_value(
                            params[slot],
                            Ty::obj_name(krusty::types::wk::any()),
                        )?;
                    }
                    self.code.array_new_fixed(
                        self.runtime.callable_references.contexts,
                        contexts as u32,
                    );
                }
            }
        }
        for local in saved {
            self.code.local_get(local);
        }
        self.code.struct_new(structure);
        if wraps_nullable {
            self.code.end();
        }
        Ok(FunctionValueClass {
            class,
            entry: invoke,
            arity: own.len(),
            captures: layout,
        })
    }

    /// The entry calling `function` on a function value whose captures `layout` places:
    /// `(this, arguments…) -> result`, every operand a reference. It unpacks the captures as
    /// `function`'s leading arguments, converts each other argument to the type `function`
    /// declares, calls it and hands its result back as a reference.
    fn function_value_entry(
        &mut self,
        function: FunId,
        layout: &CaptureLayout,
    ) -> Result<u32, Unsupported> {
        let declaration = self
            .ir
            .functions
            .get(function as usize)
            .ok_or("a function value with an invalid body identity")?;
        let own = declaration
            .params
            .get(layout.carriers.len()..)
            .ok_or("a function value capturing more than its body takes")?
            .to_vec();
        let ret = declaration.ret;
        for (parameter, &carrier) in layout.carriers.iter().enumerate() {
            if parameter_carrier(self.module, self.ir, function, parameter as u32)? != carrier {
                return Err("a function value entry whose captures differ from its value's".into());
            }
        }
        let body = self.emitted_function(function)?;
        let shape = self.runtime.function_shape(self.module, own.len());
        let parameters = own.len() as u32 + 1;
        let (result, mut entry, mut locals) = self.synthetic_code(parameters, |entry| {
            for field in 0..layout.carriers.len() as u32 {
                entry
                    .code
                    .local_get(0)
                    .ref_cast(false, HeapType::Concrete(layout.structure))
                    .struct_get(layout.structure, field + layout.first);
            }
            for (index, &param) in own.iter().enumerate() {
                let slot = index as u32 + 1;
                let tested = entry
                    .ir
                    .function_bridge_parameters(function)
                    .get(layout.carriers.len() + index)
                    .copied()
                    .flatten();
                if let Some(tested) = tested {
                    entry.check_function_argument(slot, tested)?;
                }
                entry.code.local_get(slot);
                unpack_argument(entry.module, entry.runtime, &mut entry.code, param)?;
            }
            entry.code.call(body);
            Ok::<_, Unsupported>(())
        });
        result?;
        self.pack_result(&mut entry, &mut locals, parameters, ret)?;
        let invoke = self.module.declare();
        self.module.define(
            invoke,
            Function {
                ty: shape.invoke,
                locals,
                code: entry,
            },
        );
        Ok(invoke)
    }

    /// The text a function value that is a property reference prints, as kotlinc-wasm prints it
    /// whether or not the program uses it as a `KProperty`:
    /// `property NAME (Kotlin reflection is not available)`. `None` for any other value.
    fn property_reference_text(&self, site: u32) -> Option<String> {
        let IrExpr::CallableReference(reference) = self.ir.expr(site) else {
            return None;
        };
        let krusty::ir::IrCallableReferenceTarget::Property(property) = &reference.target else {
            return None;
        };
        let name = krusty::backend::reference_names::property_function_reference_name(
            self.ir,
            self.callables,
            property,
        )?;
        Some(format!(
            "property {name} (Kotlin reflection is not available)"
        ))
    }

    /// A new function value for the callable reference `id`. Its adapter takes the referenced
    /// declaration's captures, then the bound receiver, then the caller's arguments.
    pub(super) fn callable_reference(
        &mut self,
        id: u32,
        reference: &krusty::ir::IrCallableReference,
    ) -> Result<(), Unsupported> {
        let captures: Vec<u32> = reference
            .captures
            .iter()
            .copied()
            .chain(reference.bound_receiver)
            .collect();
        let kind = self.callable_reference_kind(reference)?;
        let FunctionValueClass {
            class,
            entry,
            arity,
            captures: layout,
        } = self.function_value(
            id,
            reference.adapter,
            &captures,
            FunctionEquality::Declaration {
                kind,
                receiver: reference.bound_receiver.map(|_| reference.captures.len()),
                contexts: if self.fused_reference == Some(id) {
                    0
                } else {
                    reference.bound_context_slots().len()
                },
            },
            None,
        )?;
        // The reference's reflective classifiers were recorded on the node. Map each identity,
        // and the classifiers above it, onto this object's interface set.
        for identity in reference
            .reflective_classifiers
            .as_deref()
            .unwrap_or_default()
            .iter()
            .copied()
        {
            for classifier in classifier_and_supertypes(self.classifiers, identity) {
                self.runtime
                    .objects
                    .interfaces
                    .instance_of(class, classifier);
            }
        }
        // A reference answers `KCallable.name` with its declaration's name, whatever type the
        // program reads it through. One that cannot say its name gets no `name` member.
        if let Some(name) = krusty::backend::reference_names::callable_reference_name(
            self.ir,
            self.callables,
            reference,
        ) {
            self.runtime.reference_name(self.module, class, &name)?;
        }
        // A `KProperty` value reads its property through `get` as its entry does. A mutable one
        // writes it through `set` with the entry of its write adapter, over the same captures.
        let krusty::ir::IrCallableReferenceTarget::Property(property) = &reference.target else {
            return Ok(());
        };
        if !property.reflective {
            return Ok(());
        }
        self.runtime.property_reference_accessor(
            self.module,
            class,
            AccessorShape {
                access: PropertyAccess::Read,
                operands: arity,
            },
            entry,
        )?;
        if let Some(writer) = property.writer {
            let write = self.function_value_entry(writer, &layout)?;
            self.runtime.property_reference_accessor(
                self.module,
                class,
                AccessorShape {
                    access: PropertyAccess::Write,
                    operands: arity + 1,
                },
                write,
            )?;
        }
        Ok(())
    }

    /// Make the function value of `record`, whose boxed entry is `invoke`, an instance of the
    /// `fun interface` `target` names. The object implements every declaration of the abstract
    /// method's override family the checker froze, this module's and its dependencies' alike, each
    /// by a thunk to the entry boxing each argument and unboxing the result to that declaration's
    /// own carriers, so a call through any interface of the family dispatches to the value.
    fn implement_sam(
        &mut self,
        record: crate::interface_dispatch::ClassRef,
        invoke: u32,
        target: &krusty::ir::IrSamTarget,
    ) -> Result<(), Unsupported> {
        // The object answers `equals`, `hashCode` and `toString` with the function value's own
        // members.
        if target.requires_object_dispatch {
            return Err("a functional interface whose method is a `kotlin.Any` member".into());
        }
        if !target
            .dispatch_methods
            .iter()
            .any(|frame| frame.method == Some(target.method_target))
        {
            return Err(
                "a functional interface without its checked selected dispatch frame".into(),
            );
        }
        for frame in &target.dispatch_methods {
            if frame.parameters.len() != target.parameters.len() {
                return Err("a SAM alias with a different declared parameter count".into());
            }
        }
        // The module's interface numbers hold what the checked plan places there
        // (`class_tables::lambda_object`), the same object every backend builds.
        // An interface of the module whose converted member is the `invoke` of a function type it
        // extends has numbers of its own too, for the members it declares with bodies.
        let numbered = match target.method_target {
            krusty::ir::IrSamMethod::Module(_) => true,
            krusty::ir::IrSamMethod::FunctionTypeInvoke => {
                self.numbers.interface(target.classifier).is_some()
            }
            krusty::ir::IrSamMethod::External(_) => false,
        };
        if numbered {
            self.implement_lambda_object(record, invoke, target)?;
        } else if target
            .default_methods
            .iter()
            .any(|frame| matches!(frame.method, Some(krusty::ir::IrSamMethod::Module(_))))
        {
            return Err("a dependency's functional interface inheriting a module default".into());
        }
        // A member of a dependency's interface the converted member's family declares is named by
        // its published identity, not by a number of this module.
        let mut implemented = Vec::new();
        for frame in &target.dispatch_methods {
            match frame.method {
                Some(krusty::ir::IrSamMethod::FunctionTypeInvoke) => {
                    // Function-value construction already installed this checked family's erased
                    // invocation protocol. It is not a nominal interface member needing a new
                    // thunk.
                    let protocol = self.runtime.objects.interfaces.function_invoke(
                        self.module,
                        frame.parameters.len() + usize::from(target.suspend),
                    );
                    if !self.runtime.objects.interfaces.implements(record, protocol) {
                        return Err("a SAM function frame without its invocation protocol".into());
                    }
                    continue;
                }
                Some(krusty::ir::IrSamMethod::External(_)) => {}
                _ => continue,
            }
            let (member, library) = self.sam_dispatch_member(frame, target.suspend)?;
            if implemented.contains(&member)
                || self.runtime.objects.interfaces.implements(record, member)
            {
                continue;
            }
            let thunk = self
                .sam_dispatch_thunk(
                    invoke,
                    member,
                    &frame.parameters,
                    frame.result,
                    target.suspend,
                )
                .and_then(|thunk| {
                    self.runtime
                        .objects
                        .interfaces
                        .implement(record, member, thunk)
                });
            match thunk {
                // A library member's thunk this generator cannot write declines only a call
                // through that member, so it is recorded on the member instead.
                Err(reason) if library => self
                    .runtime
                    .objects
                    .interfaces
                    .unimplementable(member, reason),
                thunk => thunk?,
            }
            implemented.push(member);
        }
        // A default of a dependency's interface is implemented by the body its module published,
        // as it is for a class that inherits it.
        for default in krusty::backend::class_tables::lambda_object::inherited_dependency_defaults(
            self.callables,
            target,
        )? {
            let Some(member) = crate::codegen::interface_members::dependency_member(
                &mut self.runtime.objects.interfaces,
                self.module,
                default.fact,
                super::library_members::MemberRole::Function,
            )?
            else {
                continue;
            };
            if self
                .runtime
                .objects
                .interfaces
                .implements(record, member.member)
            {
                continue;
            }
            let body = self
                .calls
                .external(default.declaration)
                .ok_or("a default a dependency's interface declares with no body")?;
            self.runtime
                .objects
                .interfaces
                .implement(record, member.member, body)?;
        }
        let interfaces = &mut self.runtime.objects.interfaces;
        let hierarchy = self
            .ir
            .classifier_hierarchies
            .get(&target.classifier)
            .into_iter()
            .flatten()
            .map(|applied| applied.classifier);
        for interface in std::iter::once(target.classifier).chain(hierarchy) {
            interfaces.instance_of(record, interface);
        }
        Ok(())
    }

    /// Implement each number of the module's interfaces the object implements with what the
    /// checked plan places there: the lambda's thunk where the converted member stands, the
    /// default body (or a bridge to it at an ancestor's carriers) the plan names, or the body an
    /// implementor inherits where the plan names nothing.
    fn implement_lambda_object(
        &mut self,
        record: crate::interface_dispatch::ClassRef,
        invoke: u32,
        target: &krusty::ir::IrSamTarget,
    ) -> Result<(), Unsupported> {
        use krusty::backend::class_tables::lambda_object::{lambda_object, LambdaEntry};
        use krusty::backend::class_tables::module_slots::PlanKey;
        use krusty::backend::class_tables::Slot;
        let object = lambda_object(self.ir, self.numbers, target)?;
        if object.any_slot.is_some() {
            return Err("a functional interface whose method is a `kotlin.Any` member".into());
        }
        let frame = target
            .dispatch_methods
            .iter()
            .find(|frame| frame.method == Some(target.method_target))
            .ok_or("a functional interface without its checked selected dispatch frame")?;
        let (frame_params, frame_result) = (frame.parameters.clone(), frame.result);
        // `None` for a function type's `invoke`, which the function value answers by itself.
        let method_carriers = object
            .method
            .map(|method| {
                self.numbers
                    .function_carriers(PlanKey::Callable(method))
                    .map(|(params, result)| (params.to_vec(), result))
                    .ok_or("an interface member with no carriers")
            })
            .transpose()?;
        let ir = self.ir;
        for (number, entry) in object.entries {
            let function = |index: u32| {
                self.functions
                    .get(index as usize)
                    .copied()
                    .flatten()
                    .ok_or("an interface default with no emitted body")
            };
            let (member, function) = match entry {
                LambdaEntry::Lambda => {
                    let (params, result) = method_carriers
                        .clone()
                        .ok_or("a lambda entry without its converted member")?;
                    let member = self.sam_numbered_member(number, params, result)?;
                    let thunk = self.sam_dispatch_thunk(
                        invoke,
                        member,
                        &frame_params,
                        frame_result,
                        target.suspend,
                    )?;
                    (member, thunk)
                }
                LambdaEntry::LambdaAt(declared) => {
                    // A declaration the converted member overrides at other carriers (a generic
                    // parent's erased member) answers through a thunk at its own carriers.
                    let (params, result) = self
                        .numbers
                        .function_carriers(PlanKey::Callable(declared))
                        .map(|(params, result)| (params.to_vec(), result))
                        .ok_or("an overridden functional interface member with no carriers")?;
                    let member = self.sam_numbered_member(number, params.clone(), result)?;
                    // The carriers of a suspend member end with its continuation, which the thunk
                    // forwards on its own.
                    let forwarded = &params[..params.len() - usize::from(target.suspend)];
                    let thunk =
                        self.sam_dispatch_thunk(invoke, member, forwarded, result, target.suspend)?;
                    (member, thunk)
                }
                LambdaEntry::Body(Slot::Function(id)) => {
                    let declaration = &ir.functions[id as usize];
                    let body = function(id)?;
                    let member = self.sam_numbered_member(
                        number,
                        declaration.params.clone(),
                        declaration.ret,
                    )?;
                    (member, body)
                }
                LambdaEntry::Body(Slot::Bridge {
                    declared,
                    target_slot: None,
                    target,
                }) => {
                    let body = function(target)?;
                    let (declared, target) = (
                        &ir.functions[declared as usize],
                        &ir.functions[target as usize],
                    );
                    let member =
                        self.sam_numbered_member(number, declared.params.clone(), declared.ret)?;
                    let bridge = self.sam_default_bridge(
                        body,
                        member,
                        (&declared.params, declared.ret),
                        (&target.params, target.ret),
                    )?;
                    (member, bridge)
                }
                LambdaEntry::Body(_) => {
                    return Err("a functional interface member whose body is no function".into())
                }
                LambdaEntry::ModuleAccessor { property, setter } => {
                    let key = if setter {
                        PlanKey::Setter(property)
                    } else {
                        PlanKey::Getter(property)
                    };
                    let (operands, value) = self
                        .numbers
                        .property_carriers(key)
                        .ok_or("an interface property default of another file with no carriers")?;
                    let (params, result) = super::super::interface_members::operand_accessor_types(
                        operands.iter().copied(),
                        value,
                        setter,
                    );
                    let body = self
                        .calls
                        .module_accessor(property, setter)
                        .ok_or("an interface property default with no emitted body")?;
                    (self.sam_numbered_member(number, params, result)?, body)
                }
                LambdaEntry::ModuleFunction(callable) => {
                    let (params, result) = self
                        .numbers
                        .function_carriers(PlanKey::Callable(callable))
                        .map(|(params, result)| (params.to_vec(), result))
                        .ok_or("an interface default of another file with no carriers")?;
                    let body = self
                        .calls
                        .module(callable)
                        .ok_or("an interface default with no emitted body")?;
                    (self.sam_numbered_member(number, params, result)?, body)
                }
            };
            self.runtime
                .objects
                .interfaces
                .implement(record, member, function)?;
        }
        for (arity, callable) in object.function_defaults {
            let (params, result) = self
                .numbers
                .function_carriers(PlanKey::Callable(callable))
                .map(|(params, result)| (params.to_vec(), result))
                .ok_or("a function type's default with no carriers")?;
            let body = match ir.checked_callable_functions.get(&callable) {
                Some(&function) => self.functions.get(function as usize).copied().flatten(),
                None => self.calls.module(callable),
            }
            .ok_or("an interface default with no emitted body")?;
            let protocol = self
                .runtime
                .objects
                .interfaces
                .function_invoke(self.module, arity);
            let any = Ty::nullable(Ty::obj_name(krusty::types::wk::any()));
            let bridge = self.sam_default_bridge(
                body,
                protocol,
                (&vec![any; arity], any),
                (&params, result),
            )?;
            self.runtime
                .objects
                .interfaces
                .implement(record, protocol, bridge)?;
        }
        Ok(())
    }

    /// Bind each checked family declaration without reselecting a method or equating numbers,
    /// and whether it is a library member this module does not publish.
    fn sam_dispatch_member(
        &mut self,
        frame: &krusty::ir::IrSamMethodFrame,
        suspend: bool,
    ) -> Result<(crate::interface_dispatch::MemberRef, bool), Unsupported> {
        use super::library_members::{library_member_signature, MemberRole};
        // A suspend member's carriers end with its continuation, which the checked frame's own
        // parameters leave out.
        let (parameters, result) = krusty::backend::class_tables::module_slots::carried(
            &frame.parameters,
            frame.result,
            suspend,
        );
        let declared = super::super::interface_members::member_signature(&parameters, result)?;
        match frame.method {
            Some(krusty::ir::IrSamMethod::Module(method)) => {
                let (member, params, result) = self.sam_member(method)?;
                if super::super::interface_members::member_signature(&params, result)? != declared {
                    return Err("a module SAM alias changed its declared carriers".into());
                }
                Ok((member, false))
            }
            Some(krusty::ir::IrSamMethod::External(target)) => {
                let fact = self
                    .callables
                    .sam_declaration(target)
                    .ok_or("a SAM alias without its checked declaration")?;
                if !fact.owner_is_interface
                    || library_member_signature(fact, MemberRole::Function)? != declared
                {
                    return Err("a SAM alias changed its interface declaration frame".into());
                }
                let member = crate::codegen::interface_members::dependency_member(
                    &mut self.runtime.objects.interfaces,
                    self.module,
                    fact,
                    MemberRole::Function,
                )?
                .ok_or("a SAM alias without its declaration identity")?;
                Ok((member.member, member.library))
            }
            _ => Err("a SAM alias without a supported checked method identity".into()),
        }
    }

    /// A function taking `ancestor`'s receiver and parameters that calls the interface default
    /// `function`, which takes `default`'s, and answers `ancestor`'s result: each operand and the
    /// result cross between the two carriers a generic ancestor's and its redeclaration's types
    /// give them.
    fn sam_default_bridge(
        &mut self,
        function: u32,
        member: crate::interface_dispatch::MemberRef,
        ancestor: (&[Ty], Ty),
        default: (&[Ty], Ty),
    ) -> Result<u32, Unsupported> {
        if ancestor.0.len() != default.0.len() {
            return Err(
                "an ancestor member of a different parameter count than its default".into(),
            );
        }
        let mut code = Code::default();
        let mut locals = Vec::new();
        code.local_get(0);
        let first = ancestor.0.len() as u32 + 1;
        for (index, (&from, &to)) in ancestor.0.iter().zip(default.0).enumerate() {
            code.local_get(index as u32 + 1);
            self.bridge_value(&mut code, &mut locals, first, from, to)?;
        }
        code.call(function);
        self.bridge_value(&mut code, &mut locals, first, default.1, ancestor.1)?;
        let ty = self.runtime.objects.interfaces.ty(member);
        let thunk = self.module.declare();
        self.module.define(thunk, Function { ty, locals, code });
        Ok(thunk)
    }

    /// Convert the `from` value on top of `code`'s stack to the carrier of `to`: nothing when they
    /// are carried alike, a box when only `from` is a scalar, and an unbox or cast otherwise.
    fn bridge_value(
        &mut self,
        code: &mut Code,
        locals: &mut Vec<ValType>,
        first: u32,
        from: Ty,
        to: Ty,
    ) -> Result<(), Unsupported> {
        let (source, target) = (carrier(from)?, carrier(to)?);
        match (source, target) {
            (left, right) if left == right => Ok(()),
            (Some(ValType::Ref { .. }), Some(ValType::Ref { .. })) => {
                unpack_argument(self.module, self.runtime, code, to)
            }
            (_, Some(ValType::Ref { .. })) | (None, None) => {
                self.pack_result(code, locals, first, from)
            }
            (Some(ValType::Ref { .. }), _) => unpack_argument(self.module, self.runtime, code, to),
            _ => {
                Err("an ancestor member whose carriers differ from its default's by scalars".into())
            }
        }
    }

    /// The existing boxed lambda entry adapts each declared family frame independently.
    fn sam_dispatch_thunk(
        &mut self,
        invoke: u32,
        member: crate::interface_dispatch::MemberRef,
        params: &[Ty],
        result: Ty,
        suspend: bool,
    ) -> Result<u32, Unsupported> {
        let mut code = Code::default();
        let mut locals = Vec::new();
        // The thunk's own locals follow its receiver, its parameters and a suspend method's
        // continuation.
        let first_scratch = params.len() as u32 + 1 + u32::from(suspend);
        code.local_get(0);
        for (index, &param) in params.iter().enumerate() {
            code.local_get(index as u32 + 1);
            // A `Unit` parameter already arrives as the `Unit` instance, in a reference slot.
            if carrier(param)?.is_some() {
                self.pack_result(&mut code, &mut locals, first_scratch, param)?;
            }
        }
        // A suspend method takes the caller's continuation after its checked parameters and
        // answers the value or the suspension marker as `Any?`, as the function value's entry does.
        let result = if suspend {
            code.local_get(params.len() as u32 + 1);
            Ty::nullable(Ty::obj_name(krusty::types::wk::any()))
        } else {
            result
        };
        code.call(invoke);
        if carrier(result)?.is_none() {
            code.drop_();
        } else {
            unpack_argument(self.module, self.runtime, &mut code, result)?;
        }
        let ty = self.runtime.objects.interfaces.ty(member);
        let thunk = self.module.declare();
        self.module.define(thunk, Function { ty, locals, code });
        Ok(thunk)
    }

    /// `function(args)`, where `function` is a function value taking `params` and answering
    /// `ret`.
    pub(super) fn invoke_function(
        &mut self,
        function: u32,
        args: &[u32],
        params: &[Ty],
        ret: Ty,
    ) -> Result<(), Unsupported> {
        if params.len() != args.len() {
            return Err("a function value called with arguments that do not match it".into());
        }
        let any = Ty::obj_name(krusty::types::wk::any());
        let shape = self.runtime.function_shape(self.module, args.len());
        if !self.ir.null_receiver_is_unchecked.wasm {
            self.runtime
                .null_receiver_throws(self.module, self.classifiers)?;
        }
        self.expression(function)?;
        for (&arg, &param) in args.iter().zip(params) {
            self.value(arg, param)?;
            self.coerce_emitted_value(param, any)?;
        }
        let stub = self
            .runtime
            .objects
            .interfaces
            .stub(self.module, shape.protocol);
        self.code.call(stub);
        self.coerce_emitted_value(any, ret)
    }

    /// `startCoroutineUninterceptedOrReturnIntrinsicN(f, inputs.., completion)`: `f`'s suspend
    /// entry, which takes its inputs and then its continuation, called with `completion` as that
    /// continuation. It answers what the entry answers: `COROUTINE_SUSPENDED` or the value.
    pub(super) fn start_coroutine_unintercepted_or_return(
        &mut self,
        args: &[u32],
        params: &[Ty],
    ) -> Result<(), Unsupported> {
        let (Some((&function, operands)), Some((_, operand_params))) =
            (args.split_first(), params.split_first())
        else {
            return Err("a coroutine start without its suspend function".into());
        };
        let any = Ty::nullable(Ty::obj_name(krusty::types::wk::any()));
        self.invoke_function(function, operands, operand_params, any)
    }

    /// `value as F` for a function type `F`: the value, which must be a function value invoked
    /// with `F`'s arguments. A suspend function type is invoked with its caller's continuation as
    /// one more argument, so `suspend () -> R` and `(Continuation<R>) -> Any?` share a shape. The
    /// cast asks the value for the function interface common lowering recorded on it
    /// ([`krusty::ir::IrTypeCheck::function_interface`]). A value that is not one throws
    /// `ClassCastException`; `null` passes a nullable target and fails a non-null one as any other
    /// cast to a non-null type does.
    pub(super) fn function_cast(
        &mut self,
        arg: u32,
        null: super::exceptions::NullOperand,
        check: krusty::ir::IrTypeCheck,
    ) -> Result<(), Unsupported> {
        let non_null = null != super::exceptions::NullOperand::Passes;
        let interfaces = &mut self.runtime.objects.interfaces;
        let test = match check.function_interface {
            Some(krusty::ir::TypeCheckRole::FunctionOfArity(arity)) => {
                interfaces.function_test(self.module, usize::from(arity))
            }
            Some(krusty::ir::TypeCheckRole::SuspendFunctionOfArity(arity)) => {
                interfaces.suspend_function_test(self.module, usize::from(arity) + 1)
            }
            _ => return Err("a function cast without its checked function interface".into()),
        };
        self.value(arg, Ty::obj_name(krusty::types::wk::any()))?;
        self.reject_null(REFERENCE, null)?;
        let value = self.local(REFERENCE);
        self.code.local_tee(value);
        if !non_null {
            self.code.ref_is_null().if_(BlockType::Empty).else_();
            self.code.local_get(value);
        }
        self.code.call(test);
        self.throw_class_cast_unless()?;
        if !non_null {
            self.code.end();
        }
        self.code.local_get(value);
        Ok(())
    }

    /// Physical callable arity from the checked function type or frozen classifier role.
    pub(super) fn function_arity(&self, ty: Ty) -> Option<usize> {
        match ty.non_null().kind() {
            TyKind::Fun(signature) => Some(signature.params.len() + usize::from(signature.suspend)),
            TyKind::Obj(classifier, _) => match self.classifiers.classifier(classifier)?.role {
                Some(krusty::types::ClassifierRole::FunctionOfArity(arity)) => {
                    Some(usize::from(arity))
                }
                Some(krusty::types::ClassifierRole::SuspendFunctionOfArity(arity)) => {
                    Some(usize::from(arity) + 1)
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn is_suspend_function_type(&self, ty: Ty) -> bool {
        match ty.non_null().kind() {
            TyKind::Fun(signature) => signature.suspend,
            TyKind::Obj(classifier, _) => {
                self.classifiers.classifier(classifier).is_some_and(|fact| {
                    matches!(
                        fact.role,
                        Some(krusty::types::ClassifierRole::SuspendFunctionOfArity(_))
                    )
                })
            }
            _ => false,
        }
    }

    /// Safe casts and `is` of suspend functions additionally require semantic suspension
    /// membership. Explicit casts above retain Kotlin's physical FunctionN check.
    pub(super) fn function_type_test(
        &mut self,
        arity: usize,
        nullable: bool,
        requires_suspend: bool,
    ) {
        let value = self.local(REFERENCE);
        self.code.local_set(value);
        let interfaces = &mut self.runtime.objects.interfaces;
        let test = if requires_suspend {
            interfaces.suspend_function_test(self.module, arity)
        } else {
            interfaces.function_test(self.module, arity)
        };
        self.code.local_get(value).call(test);
        if nullable {
            self.code
                .local_get(value)
                .ref_is_null()
                .op(super::super::super::runtime::OR32);
        }
    }

    /// Emit a runtime type test for the operand in local `slot` against `ty`, leaving `1`/`0` on
    /// the stack when a nominal test is available, or `false` when an unboxed library value class
    /// has no nominal box layout.
    pub(in crate::codegen::lower) fn emit_argument_type_test(
        &mut self,
        slot: u32,
        ty: Ty,
    ) -> Result<bool, Unsupported> {
        let tested = ty.non_null();
        let nullable = ty.is_nullable();
        // The host owns an external interface's values, and kotlinc's bridge casts to it unchecked.
        if tested.obj_internal().is_some_and(|classifier| {
            self.classifiers.classifier(classifier).is_some_and(|fact| {
                fact.role == Some(krusty::types::ClassifierRole::ExternalInterface)
            })
        }) {
            return Ok(false);
        }
        // A library value class with no nominal box layout supplies its carrier directly.
        // Its logical classifier cannot be tested at this boundary.
        if let Some(classifier) = tested.obj_internal() {
            if self
                .classifiers
                .classifier(classifier)
                .is_some_and(|fact| fact.value_underlying.is_some())
                && !crate::boxes::is_boxed_scalar(tested)
                && self.class_structure(tested)?.is_none()
                && self
                    .calls
                    .instance(&krusty::backend::instance_links::InstanceEntry::TypeTest(
                        classifier,
                    ))
                    .is_none()
            {
                return Ok(false);
            }
        }
        self.code.local_get(slot);
        match tested {
            Ty::Nothing if !nullable => {
                self.code.drop_().i32_const(0);
            }
            Ty::Nothing | Ty::Null => {
                self.code.ref_is_null();
            }
            scalar if crate::boxes::is_boxed_scalar(scalar) => {
                let form = self
                    .boxed_form(scalar)?
                    .ok_or("a function parameter without its box")?;
                self.code
                    .ref_test(nullable, HeapType::Concrete(form.structure));
            }
            _ => self.reference_type_test(tested, nullable)?,
        }
        Ok(true)
    }

    /// Reject mismatched erased inputs through Kotlin's exception tag before reading a
    /// narrower carrier or handing the value to the typed function body.
    pub(in crate::codegen::lower) fn check_function_argument(
        &mut self,
        slot: u32,
        ty: Ty,
    ) -> Result<(), Unsupported> {
        if self.emit_argument_type_test(slot, ty)? {
            self.throw_class_cast_unless()?;
        }
        Ok(())
    }

    /// Convert the `ty` value on top of `code`'s stack to a reference, `Unit` to `kotlin.Unit`,
    /// through scratch locals following the parameters, recorded together in `locals`.
    fn pack_result(
        &mut self,
        code: &mut Code,
        locals: &mut Vec<ValType>,
        parameters: u32,
        ty: Ty,
    ) -> Result<(), Unsupported> {
        match carrier(ty)? {
            None => {
                let unit = self.runtime.unit_object(self.module);
                code.global_get(unit);
            }
            Some(ValType::Ref { .. }) => {}
            Some(value) => {
                let form = self
                    .runtime
                    .box_form(self.module, ty, value)?
                    .ok_or_else(|| {
                        format!("a function value answering a `{}` value", describe(ty))
                    })?;
                let scratch = form.needs_scratch().then(|| {
                    locals.push(value);
                    parameters + locals.len() as u32 - 1
                });
                form.emit_box(code, scratch);
            }
        }
        Ok(())
    }
}

/// `classifier` and every classifier above it, each once.
fn classifier_and_supertypes(
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    classifier: krusty::types::TypeName,
) -> Vec<krusty::types::TypeName> {
    let mut found = vec![classifier];
    let mut next = 0;
    while let Some(&current) = found.get(next) {
        next += 1;
        let Some(fact) = classifiers.classifier(current) else {
            continue;
        };
        for &supertype in &fact.supertypes {
            if !found.contains(&supertype) {
                found.push(supertype);
            }
        }
    }
    found
}

/// Read the physical carrier of an already checked argument or result.
fn unpack_argument(
    module: &mut Module,
    runtime: &mut Runtime,
    code: &mut Code,
    ty: Ty,
) -> Result<(), Unsupported> {
    match parameter_carrier_of(ty)? {
        REFERENCE => Ok(()),
        ValType::Ref { heap, .. } => {
            code.ref_cast(true, heap);
            Ok(())
        }
        value => {
            let form = runtime
                .box_form(module, ty, value)?
                .ok_or_else(|| format!("a function value taking a `{}` value", describe(ty)))?;
            form.emit_unbox(code);
            Ok(())
        }
    }
}
