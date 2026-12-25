//! The class a property reference compiles to: its `PropertyReferenceNImpl` carrier, constructor,
//! `get`/`set` dispatch to the property's accessors and singleton instance.

use super::*;

fn emit_object_as(cw: &mut ClassWriter, code: &mut CodeBuilder, ty: Ty) {
    let ty = ir_ty_to_jvm(&ty);
    if ty.is_jvm_scalar() {
        // kotlinc coerces an erased `Object` to a number through `java/lang/Number`.
        unbox_prim_from(cw, code, Ty::obj("java/lang/Object"), ty);
    } else if let Some(internal) = checkcast_internal(ty) {
        let class = cw.class_ref(&internal);
        code.checkcast(class);
    }
}

fn property_getter_descriptor(pr: &krusty::ir::PropRef, ext: bool) -> String {
    match (&pr.getter_descriptor, ext) {
        (Some(descriptor), _) => descriptor.clone(),
        (None, false) => format!("(){}", type_descriptor(ir_ty_to_jvm(&pr.prop_ty))),
        (None, true) => unreachable!(
            "a checked extension-property reference reached JVM emission without its getter descriptor"
        ),
    }
}

fn property_setter_target(pr: &krusty::ir::PropRef, ext: bool) -> (String, String) {
    let name = pr
        .setter_name
        .clone()
        .unwrap_or_else(|| property_setter_name(&pr.prop_name));
    let descriptor = match (&pr.setter_descriptor, ext) {
        (Some(descriptor), _) => descriptor.clone(),
        (None, false) => format!("({})V", type_descriptor(ir_ty_to_jvm(&pr.prop_ty))),
        (None, true) => unreachable!(
            "a checked mutable extension-property reference reached JVM emission without its setter descriptor"
        ),
    };
    (name, descriptor)
}

struct PropertyCallTarget<'a> {
    owner: &'a str,
    facade: Option<&'a str>,
    array_length: bool,
    name: &'a str,
    descriptor: &'a str,
    params: &'a [Ty],
    owner_is_interface: bool,
    boxed_value_class: Option<TypeName>,
    /// The receiver is a value class's boxed object while the accessor takes its carrier.
    unboxed_receiver_value_class: Option<TypeName>,
    field_access: Option<&'a crate::property_references::PropertyFieldAccess>,
    /// The carrier and the declared types of the context arguments it holds.
    contexts: BoundContexts<'a>,
    /// The accessor is a static of a named object: the receiver is not an argument.
    receiverless: bool,
    typed_receiver: bool,
}

/// The context arguments a carrier holds in `boundContextArguments`, read back at each accessor
/// call (`CallableReferencesToContextual`).
#[derive(Clone, Copy)]
struct BoundContexts<'a> {
    carrier: &'a str,
    types: &'a [Ty],
    /// For each context, the value class and erased carrier the accessor takes in its place.
    value_class_carriers: &'a [Option<(TypeName, Ty)>],
}

impl BoundContexts<'_> {
    /// Push each context from `this.boundContextArguments`, cast or unboxed to its declared type.
    /// A nullable value-class context's bound `null` reaches its (nullable) carrier unchanged.
    fn emit(&self, cw: &mut ClassWriter, code: &mut CodeBuilder) {
        for (index, ty) in self.types.iter().enumerate() {
            code.aload(0);
            let field = cw.fieldref(self.carrier, "boundContextArguments", "[Ljava/lang/Object;");
            code.getfield(field, 1);
            code.push_int(index as i32, cw);
            code.array_load(0x32, 1);
            emit_object_as(cw, code, *ty);
            if let Some((value_class, carrier)) = self.carrier_of(index) {
                property_reference_values::value_class_boundary_conversion(
                    cw,
                    code,
                    ty.is_nullable(),
                    |cw, code| {
                        let owner = value_class.render();
                        let unbox = cw.methodref(
                            &owner,
                            "unbox-impl",
                            &format!("(){}", type_descriptor(ir_ty_to_jvm(&carrier))),
                        );
                        code.invokevirtual(unbox, 0, slot_words(ir_ty_to_jvm(&carrier)) as i32);
                    },
                );
            }
        }
    }

    fn carrier_of(&self, index: usize) -> Option<(TypeName, Ty)> {
        self.value_class_carriers.get(index).copied().flatten()
    }

    fn words(&self) -> i32 {
        self.types
            .iter()
            .enumerate()
            .map(|(index, ty)| {
                let physical = self.carrier_of(index).map_or(*ty, |(_, carrier)| carrier);
                slot_words(ir_ty_to_jvm(&physical)) as i32
            })
            .sum()
    }
}

struct PropertyReferenceTarget {
    owner: String,
    /// The property is the underlying storage of the value class it is read from: its value IS
    /// the box's carrier, which kotlinc reads with `unbox-impl` in place of the getter the
    /// reference reports.
    reads_value_class_storage: bool,
    call_owner: String,
    reflection_facade: Option<String>,
    getter_facade: Option<String>,
    setter_facade: Option<String>,
    array_length: bool,
    getter_descriptor: String,
    getter_params: Vec<Ty>,
    getter_ret: Ty,
    getter_constant: Option<IrConst>,
    getter_constant_line: u32,
    signature: String,
    getter_field: Option<crate::property_references::PropertyFieldAccess>,
    setter_field: Option<crate::property_references::PropertyFieldAccess>,
    boxed_value_class: Option<TypeName>,
    unboxed_receiver_value_class: Option<TypeName>,
    /// For each bound context, the value class and erased carrier its accessor takes.
    context_carriers: Vec<Option<(TypeName, Ty)>>,
    carrier: String,
    /// The accessor is a static of a named object and takes no receiver.
    getter_receiverless: bool,
    setter_receiverless: bool,
    script_receiver_descriptor: Option<String>,
}

impl PropertyReferenceTarget {
    fn new(
        ir: &IrFile,
        property: &krusty::ir::PropRef,
        realization: &crate::property_references::PropertyReferenceRealization,
        facade: &str,
        carrier: &str,
    ) -> Self {
        let semantic_owner = property.owner().expect("property reference owner");
        let array_owner = krusty::jvm::names::array_class_descriptor(&semantic_owner);
        let owner = array_owner.clone().unwrap_or_else(|| {
            krusty::jvm::jvm_class_map::to_jvm_internal(&semantic_owner).to_string()
        });
        let semantic_call_owner = property
            .call_owner()
            .expect("property reference call owner");
        let call_owner = krusty::jvm::names::array_class_descriptor(&semantic_call_owner)
            .unwrap_or_else(|| {
                krusty::jvm::jvm_class_map::to_jvm_internal(&semantic_call_owner).to_string()
            });
        let physical_facade = property.ext_facade_or_facade(facade);
        // A private member accessor bridge is static only as an invocation detail. Reporting its
        // owner as a facade would set CallableReference's top-level flag and make the mutable view
        // of the property unequal to an immutable reference to the same declaration.
        let reflection_facade = (realization.accessor_role
            != crate::property_references::PropertyAccessorRole::AccessBridge)
            .then(|| physical_facade.clone())
            .flatten();
        let getter_facade = realization
            .getter_bridge_owner
            .or(realization.object_static.getter)
            .map(TypeName::render)
            .or_else(|| physical_facade.clone());
        let setter_facade = realization
            .setter_bridge_owner
            .or(realization.object_static.setter)
            .map(TypeName::render)
            .or(physical_facade);
        let getter_descriptor = property_getter_descriptor(property, getter_facade.is_some());
        let (getter_params, getter_ret) = parse_physical_method_desc(&getter_descriptor)
            .expect("validated property getter descriptor");
        let signature = realization
            .reflection_getter
            .as_ref()
            .map(|(name, descriptor)| format!("{name}{descriptor}"))
            .unwrap_or_else(|| format!("{}{getter_descriptor}", property.getter_name));
        Self {
            owner,
            reads_value_class_storage: realization.declares_value_class_storage
                && !property.static_dispatch,
            call_owner,
            array_length: array_owner.is_some() && reflection_facade.is_none(),
            signature,
            reflection_facade,
            getter_facade,
            setter_facade,
            getter_descriptor,
            getter_params,
            getter_ret: ir_ty_to_jvm(&getter_ret),
            getter_constant: realization.getter_constant.clone(),
            getter_constant_line: realization.getter_constant_line,
            getter_field: realization.getter_field.clone(),
            setter_field: realization.setter_field.clone(),
            boxed_value_class: realization.boxed_value_class,
            unboxed_receiver_value_class: realization.unboxed_receiver_value_class,
            context_carriers: realization.unboxed_context_value_classes.clone(),
            carrier: carrier.to_owned(),
            getter_receiverless: realization.object_static.getter.is_some(),
            setter_receiverless: realization.object_static.setter.is_some(),
            script_receiver_descriptor: crate::property_references::script_receiver_capture(
                ir, property,
            )
            .map(|script| type_descriptor(Ty::obj_name(script))),
        }
    }

    fn getter<'a>(&'a self, property: &'a krusty::ir::PropRef) -> PropertyCallTarget<'a> {
        PropertyCallTarget {
            owner: &self.call_owner,
            facade: self.getter_facade.as_deref(),
            array_length: self.array_length,
            name: if self.reads_value_class_storage {
                "unbox-impl"
            } else {
                &property.getter_name
            },
            descriptor: &self.getter_descriptor,
            params: &self.getter_params,
            owner_is_interface: property.owner_is_interface,
            boxed_value_class: self.boxed_value_class,
            unboxed_receiver_value_class: self.unboxed_receiver_value_class,
            field_access: self.getter_field.as_ref(),
            contexts: BoundContexts {
                carrier: &self.carrier,
                types: &property.context_types,
                value_class_carriers: &self.context_carriers,
            },
            receiverless: self.getter_receiverless,
            typed_receiver: self.script_receiver_descriptor.is_some(),
        }
    }

    fn setter<'a>(
        &'a self,
        property: &'a krusty::ir::PropRef,
        name: &'a str,
        descriptor: &'a str,
        params: &'a [Ty],
    ) -> PropertyCallTarget<'a> {
        PropertyCallTarget {
            owner: &self.call_owner,
            facade: self.setter_facade.as_deref(),
            array_length: false,
            name,
            descriptor,
            params,
            owner_is_interface: property.owner_is_interface,
            boxed_value_class: self.boxed_value_class,
            unboxed_receiver_value_class: self.unboxed_receiver_value_class,
            field_access: self.setter_field.as_ref(),
            contexts: BoundContexts {
                carrier: &self.carrier,
                types: &property.context_types,
                value_class_carriers: &self.context_carriers,
            },
            receiverless: self.setter_receiverless,
            typed_receiver: self.script_receiver_descriptor.is_some(),
        }
    }

    fn emit_bound_receiver(&self, cw: &mut ClassWriter, code: &mut CodeBuilder) {
        let (field, descriptor) = self
            .script_receiver_descriptor
            .as_deref()
            .map_or(("receiver", "Ljava/lang/Object;"), |descriptor| {
                ("this$0", descriptor)
            });
        code.aload(0);
        let reference = cw.fieldref(&self.carrier, field, descriptor);
        code.getfield(reference, 1);
    }
}

struct PropertyReferenceConstructorHost<'a> {
    run: &'a EmitRun,
    class: &'a str,
    superclass: &'a str,
}

fn emit_property_reference_constructor(
    cw: &mut ClassWriter,
    host: PropertyReferenceConstructorHost<'_>,
    property: &krusty::ir::PropRef,
    target: &PropertyReferenceTarget,
    bound: bool,
    public: bool,
) {
    let PropertyReferenceConstructorHost {
        run,
        class,
        superclass,
    } = host;
    let contextual = !property.context_types.is_empty();
    let object_array = if contextual {
        "[Ljava/lang/Object;"
    } else {
        ""
    };
    let reflect_receiver = bound && target.script_receiver_descriptor.is_none();
    let object = if reflect_receiver {
        "Ljava/lang/Object;"
    } else {
        ""
    };
    let receiver = target
        .script_receiver_descriptor
        .as_deref()
        .unwrap_or(object);
    let own_descriptor = format!("({object_array}{receiver})V");
    let own_slots = u16::from(contextual) + u16::from(bound) + 1;
    seed_method_header(cw, "<init>", &own_descriptor);
    let mut code = CodeBuilder::new(own_slots);
    if let Some(descriptor) = target.script_receiver_descriptor.as_deref() {
        code.aload(0);
        code.aload(own_slots - 1);
        let field = cw.fieldref(class, "this$0", descriptor);
        code.putfield(field, 1);
    }
    code.aload(0);
    if contextual {
        code.aload(1);
    }
    if reflect_receiver {
        code.aload(own_slots - 1);
    }
    code.ldc_class(
        target.reflection_facade.as_deref().unwrap_or(&target.owner),
        cw,
    );
    code.push_string(&property.prop_name, cw);
    code.push_string(&target.signature, cw);
    code.push_int(target.reflection_facade.is_some() as i32, cw);
    let descriptor =
        format!("({object_array}{object}Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V");
    let constructor = cw.methodref(superclass, "<init>", &descriptor);
    code.invokespecial(
        constructor,
        4 + i32::from(contextual) + i32::from(reflect_receiver),
        0,
    );
    code.ret_void();
    // Public in an inline function's scope, whose callers construct the class from anywhere.
    if public {
        run.finish_code::<0x0001>(cw, "<init>", &own_descriptor, &mut code, own_slots);
    } else {
        run.finish_code::<0x0000>(cw, "<init>", &own_descriptor, &mut code, own_slots);
    }
    let mut receiver: Vec<(&str, &str)> = Vec::new();
    if contextual {
        receiver.push((
            function_reference_invoke::CONTEXT_ARGUMENTS_PARAMETER_NAME,
            "[Ljava/lang/Object;",
        ));
    }
    if let Some(descriptor) = target.script_receiver_descriptor.as_deref() {
        receiver.push(("$receiver", descriptor));
    } else if bound {
        receiver.push(("receiver", "Ljava/lang/Object;"));
    }
    let receiver = &receiver[..];
    let locals = function_reference_invoke::reference_constructor_locals(cw, class, receiver);
    cw.set_method_debug("<init>", &own_descriptor, None, &locals);
}

impl PropertyCallTarget<'_> {
    fn emit_get(&self, cw: &mut ClassWriter, code: &mut CodeBuilder, ret: Ty) {
        if let Some(access) = self.field_access {
            let physical = ir_ty_to_jvm(&access.ty);
            let owner = access.owner.render();
            let field = cw.fieldref(&owner, &access.name, &type_descriptor(physical));
            if access.is_static {
                code.pop();
                code.getstatic(field, slot_words(physical) as i32);
            } else {
                emit_object_as(cw, code, Ty::obj_name(access.owner));
                code.getfield(field, slot_words(physical) as i32);
            }
            return;
        }
        if self.array_length {
            let class = cw.class_ref(self.owner);
            code.checkcast(class);
            code.arraylength();
        } else if let Some(facade) = self.facade.filter(|_| self.receiverless) {
            // A named object's static accessor takes the contexts alone.
            let method = cw.methodref(facade, self.name, self.descriptor);
            code.invokestatic(method, self.contexts.words(), slot_words(ret) as i32);
        } else if let Some(facade) = self.facade {
            // `access$getX$cp()` takes no receiver. The bound reference still captured the
            // companion instance for reflection; the read itself does not use it.
            if self.params.is_empty() {
                code.pop();
                let method = cw.methodref(facade, self.name, self.descriptor);
                code.invokestatic(method, 0, slot_words(ret) as i32);
            } else {
                // The contexts were pushed ahead of the receiver; the receiver follows them.
                let receiver = self.contexts.types.len();
                adapt_property_reference_value(
                    cw,
                    code,
                    self.unboxed_receiver_value_class,
                    self.params[receiver],
                );
                let method = cw.methodref(facade, self.name, self.descriptor);
                code.invokestatic(
                    method,
                    self.contexts.words() + slot_words(ir_ty_to_jvm(&self.params[receiver])) as i32,
                    slot_words(ret) as i32,
                );
            }
        } else if let Some(value_class) = self.unboxed_receiver_value_class {
            // A MEMBER of a value class: its accessor is realized as a static method over the
            // carrier on the value class itself, so the receiver is unboxed and the call is static.
            adapt_property_reference_value(cw, code, Some(value_class), self.params[0]);
            let method = cw.methodref(self.owner, self.name, self.descriptor);
            code.invokestatic(
                method,
                slot_words(ir_ty_to_jvm(&self.params[0])) as i32,
                slot_words(ret) as i32,
            );
        } else {
            if !self.typed_receiver {
                emit_object_as(cw, code, Ty::obj(self.owner));
            }
            self.contexts.emit(cw, code);
            if self.owner_is_interface {
                let method = cw.interface_methodref(self.owner, self.name, self.descriptor);
                code.invokeinterface(method, self.contexts.words(), slot_words(ret) as i32);
            } else {
                let method = cw.methodref(self.owner, self.name, self.descriptor);
                code.invokevirtual(method, self.contexts.words(), slot_words(ret) as i32);
            }
        }
    }

    fn emit_set(&self, cw: &mut ClassWriter, code: &mut CodeBuilder, value_local: u16) {
        if let Some(access) = self.field_access {
            let physical = ir_ty_to_jvm(&access.ty);
            if access.is_static {
                code.pop();
            } else {
                emit_object_as(cw, code, Ty::obj_name(access.owner));
            }
            code.aload(value_local);
            self.emit_property_value(cw, code, physical);
            let owner = access.owner.render();
            let field = cw.fieldref(&owner, &access.name, &type_descriptor(physical));
            if access.is_static {
                code.putstatic(field, slot_words(physical) as i32);
            } else {
                code.putfield(field, slot_words(physical) as i32);
            }
            return;
        }
        if let Some(facade) = self.facade.filter(|_| self.receiverless) {
            // A named object's static accessor takes the contexts and the value.
            code.aload(value_local);
            let value = self.contexts.types.len();
            self.emit_property_value(cw, code, self.params[value]);
            let arg_words = self
                .params
                .iter()
                .map(|param| slot_words(ir_ty_to_jvm(param)) as i32)
                .sum();
            let method = cw.methodref(facade, self.name, self.descriptor);
            code.invokestatic(method, arg_words, 0);
        } else if let Some(facade) = self.facade {
            // A hoisted companion bridge is static and takes only the value. The bound
            // reference still captured the companion instance; the write does not pass it.
            if self.params.len() == 1 {
                code.pop();
                code.aload(value_local);
                self.emit_property_value(cw, code, self.params[0]);
            } else {
                let receiver = self.contexts.types.len();
                adapt_property_reference_value(
                    cw,
                    code,
                    self.unboxed_receiver_value_class,
                    self.params[receiver],
                );
                code.aload(value_local);
                self.emit_property_value(cw, code, self.params[receiver + 1]);
            }
            let arg_words = self
                .params
                .iter()
                .map(|param| slot_words(ir_ty_to_jvm(param)) as i32)
                .sum();
            let method = cw.methodref(facade, self.name, self.descriptor);
            code.invokestatic(method, arg_words, 0);
        } else if let Some(value_class) = self.unboxed_receiver_value_class {
            adapt_property_reference_value(cw, code, Some(value_class), self.params[0]);
            code.aload(value_local);
            self.emit_property_value(cw, code, self.params[1]);
            let arg_words = self
                .params
                .iter()
                .map(|param| slot_words(ir_ty_to_jvm(param)) as i32)
                .sum();
            let method = cw.methodref(self.owner, self.name, self.descriptor);
            code.invokestatic(method, arg_words, 0);
        } else {
            if !self.typed_receiver {
                emit_object_as(cw, code, Ty::obj(self.owner));
            }
            self.contexts.emit(cw, code);
            let value = self.contexts.types.len();
            code.aload(value_local);
            self.emit_property_value(cw, code, self.params[value]);
            let value_words =
                self.contexts.words() + slot_words(ir_ty_to_jvm(&self.params[value])) as i32;
            if self.owner_is_interface {
                let method = cw.interface_methodref(self.owner, self.name, self.descriptor);
                code.invokeinterface(method, value_words, 0);
            } else {
                let method = cw.methodref(self.owner, self.name, self.descriptor);
                code.invokevirtual(method, value_words, 0);
            }
        }
    }

    fn emit_property_value(&self, cw: &mut ClassWriter, code: &mut CodeBuilder, physical: Ty) {
        adapt_property_reference_value(cw, code, self.boxed_value_class, physical);
    }
}

/// Bring an erased `Object` on the stack to the accessor's PHYSICAL parameter type: a value class's
/// boxed object is cast and unboxed to its carrier, anything else is cast or unboxed as usual.
fn adapt_property_reference_value(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    boxed_value_class: Option<TypeName>,
    physical: Ty,
) {
    let Some(value_class) = boxed_value_class else {
        emit_object_as(cw, code, physical);
        return;
    };
    let owner = value_class.render();
    let class = cw.class_ref(&owner);
    code.checkcast(class);
    let descriptor = format!("(){}", type_descriptor(ir_ty_to_jvm(&physical)));
    let method = cw.methodref(&owner, "unbox-impl", &descriptor);
    code.invokevirtual(method, 0, slot_words(ir_ty_to_jvm(&physical)) as i32);
}

/// Emit a synthesized property-reference singleton (`Type$prop$N extends PropertyReference1Impl`):
/// a package-private `final` class with a `public static final INSTANCE`, a constructor
/// `super(owner.class, name, "getName()desc", 0)`, a `get(Object)Object` override that reads
/// `((Owner) it).getName()` (boxing a primitive), and a `<clinit>` that builds the singleton. `.name`
/// is inherited from `PropertyReference1Impl` (returns the constructor's name argument).
pub(super) fn emit_prop_ref_class(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    facade: &str,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    let pr = c.prop_ref.as_ref().unwrap();
    let realization = env
        .property_reference_realizations
        .get(c.fq_name_id())
        .expect("a synthesized property reference must retain its JVM realization");
    if pr.static_dispatch {
        return emit_toplevel_prop_ref_class(ir, c, pr, realization, facade, env, opts);
    }
    if pr.bound {
        return emit_bound_prop_ref_class(ir, c, pr, facade, env, opts);
    }
    let fq = c.fq_name();
    let superclass = c.superclass();
    let mut cw = property_reference_writer(ir, c, env, opts);

    let target = PropertyReferenceTarget::new(ir, pr, realization, facade, &fq);
    emit_property_reference_constructor(
        &mut cw,
        PropertyReferenceConstructorHost {
            run: env.run,
            class: &fq,
            superclass: &superclass,
        },
        pr,
        &target,
        false,
        super::enclosure::in_inline_function_scope(ir, c),
    );

    if let Some(get) = pr.get {
        // A spliced getter's body is the carrier's own `get`.
        emit_method(
            ir,
            get,
            MethodSlot {
                static_owner: StaticOwner::Class(c.fq_name),
                instance: true,
            },
            &c.fq_name(),
            facade,
            &mut cw,
            env,
        );
    } else {
        seed_method_header(&mut cw, "get", "(Ljava/lang/Object;)Ljava/lang/Object;");
        let mut get = CodeBuilder::new(2);
        if let Some(constant) = target.getter_constant.as_ref() {
            if target.getter_constant_line != 0 {
                get.mark_line(target.getter_constant_line);
            }
            constant_emission::emit(constant, &mut get, &mut cw);
            // The return follows the value and precedes its boxing.
            if target.getter_constant_line != 0 && c.decl_line != 0 {
                get.mark_line(c.decl_line);
            }
        } else {
            // An extension accessor takes the contexts ahead of its receiver.
            if target.getter_facade.is_some() {
                BoundContexts {
                    carrier: &fq,
                    types: &pr.context_types,
                    value_class_carriers: &realization.unboxed_context_value_classes,
                }
                .emit(&mut cw, &mut get);
            }
            if !target.getter_receiverless {
                get.aload(1);
            }
            target
                .getter(pr)
                .emit_get(&mut cw, &mut get, target.getter_ret);
        }
        box_property_reference_value(
            &mut cw,
            &mut get,
            pr,
            realization.boxed_value_class,
            target.getter_ret,
        );
        get.areturn();
        env.run.finish_code::<0x0001>(
            &mut cw,
            "get",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &mut get,
            2,
        );
        attach_accessor_debug(
            &mut cw,
            c,
            "get",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &["receiver0"],
        );
    }

    if pr.mutable {
        let (setter, setter_desc) = property_setter_target(pr, target.setter_facade.is_some());
        let (setter_params, _) =
            parse_physical_method_desc(&setter_desc).expect("validated property setter descriptor");
        seed_method_header(&mut cw, "set", "(Ljava/lang/Object;Ljava/lang/Object;)V");
        let mut set = CodeBuilder::new(3);
        if target.setter_facade.is_some() {
            BoundContexts {
                carrier: &fq,
                types: &pr.context_types,
                value_class_carriers: &realization.unboxed_context_value_classes,
            }
            .emit(&mut cw, &mut set);
        }
        if !target.setter_receiverless {
            set.aload(1);
        }
        target
            .setter(pr, &setter, &setter_desc, &setter_params)
            .emit_set(&mut cw, &mut set, 2);
        set.ret_void();
        env.run.finish_code::<0x0001>(
            &mut cw,
            "set",
            "(Ljava/lang/Object;Ljava/lang/Object;)V",
            &mut set,
            3,
        );
        attach_accessor_debug(
            &mut cw,
            c,
            "set",
            "(Ljava/lang/Object;Ljava/lang/Object;)V",
            &["receiver0", "value"],
        );
    }

    // A carrier with bound contexts is constructed per use; it has no singleton.
    if pr.context_types.is_empty() {
        emit_singleton_instance_clinit(env.run, &mut cw, &fq);
        // kotlinc visits a carrier's fields after its methods.
        add_singleton_instance_field(&mut cw, &fq);
    }
    super::metadata_policy::finish_reference_class(cw, env, ir, c)
}

/// Emit a bound property-reference (`obj::prop` → `PropertyReference0Impl` subclass): a constructor
/// `(Object receiver)` delegating to `super(receiver, owner.class, name, "getName()desc", 0)` (the base
/// stores the receiver), and a no-arg `get()` reading `((Owner) this.receiver).getName()`. Constructed
/// per use with the captured receiver — no `INSTANCE` singleton.
fn emit_bound_prop_ref_class(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    pr: &krusty::ir::PropRef,
    facade: &str,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    let fq = c.fq_name();
    let superclass = c.superclass();
    let mut cw = property_reference_writer(ir, c, env, opts);

    let realization = env
        .property_reference_realizations
        .get(c.fq_name_id())
        .expect("a synthesized property reference must retain its JVM realization");
    let target = PropertyReferenceTarget::new(ir, pr, realization, facade, &fq);
    emit_property_reference_constructor(
        &mut cw,
        PropertyReferenceConstructorHost {
            run: env.run,
            class: &fq,
            superclass: &superclass,
        },
        pr,
        &target,
        true,
        super::enclosure::in_inline_function_scope(ir, c),
    );

    // `get()Object`: for a member ref `((Owner) this.receiver).getName()`; for an extension ref
    // `Facade.getName((Owner) this.receiver)`. Boxed if primitive.
    if let Some(get) = pr.get {
        // A spliced getter's body is the carrier's own `get`.
        emit_method(
            ir,
            get,
            MethodSlot {
                static_owner: StaticOwner::Class(c.fq_name),
                instance: true,
            },
            &c.fq_name(),
            facade,
            &mut cw,
            env,
        );
    } else {
        seed_method_header(&mut cw, "get", "()Ljava/lang/Object;");
        let mut get = CodeBuilder::new(1);
        if let Some(constant) = target.getter_constant.as_ref() {
            if target.getter_constant_line != 0 {
                get.mark_line(target.getter_constant_line);
            }
            constant_emission::emit(constant, &mut get, &mut cw);
            // The return follows the value and precedes its boxing.
            if target.getter_constant_line != 0 && c.decl_line != 0 {
                get.mark_line(c.decl_line);
            }
        } else {
            if target.getter_facade.is_some() {
                BoundContexts {
                    carrier: &fq,
                    types: &pr.context_types,
                    value_class_carriers: &realization.unboxed_context_value_classes,
                }
                .emit(&mut cw, &mut get);
            }
            // kotlinc names the inherited field through the carrier itself.
            if !target.getter_receiverless {
                target.emit_bound_receiver(&mut cw, &mut get);
            }
            target
                .getter(pr)
                .emit_get(&mut cw, &mut get, target.getter_ret);
        }
        box_property_reference_value(
            &mut cw,
            &mut get,
            pr,
            realization.boxed_value_class,
            target.getter_ret,
        );
        get.areturn();
        env.run
            .finish_code::<0x0001>(&mut cw, "get", "()Ljava/lang/Object;", &mut get, 1);
        attach_accessor_debug(&mut cw, c, "get", "()Ljava/lang/Object;", &[]);
    }

    // `set(Object)V` (a bound `var` reference): `((Owner) this.receiver).setName(v)` after
    // casting/unboxing the argument to the property type.
    if pr.mutable {
        let (setter, setter_desc) = property_setter_target(pr, target.setter_facade.is_some());
        let (setter_params, _) =
            parse_physical_method_desc(&setter_desc).expect("validated property setter descriptor");
        seed_method_header(&mut cw, "set", "(Ljava/lang/Object;)V");
        let mut set = CodeBuilder::new(2);
        if target.setter_facade.is_some() {
            BoundContexts {
                carrier: &fq,
                types: &pr.context_types,
                value_class_carriers: &realization.unboxed_context_value_classes,
            }
            .emit(&mut cw, &mut set);
        }
        if !target.setter_receiverless {
            target.emit_bound_receiver(&mut cw, &mut set);
        }
        target
            .setter(pr, &setter, &setter_desc, &setter_params)
            .emit_set(&mut cw, &mut set, 1);
        set.ret_void();
        env.run
            .finish_code::<0x0001>(&mut cw, "set", "(Ljava/lang/Object;)V", &mut set, 2);
        attach_accessor_debug(&mut cw, c, "set", "(Ljava/lang/Object;)V", &["value"]);
    }
    if let Some(descriptor) = target.script_receiver_descriptor.as_deref() {
        cw.add_field(0x1010, "this$0", descriptor);
    }
    super::metadata_policy::finish_reference_class(cw, env, ir, c)
}

/// Emit a top-level property reference (`::foo` → `(Mutable)PropertyReference0Impl` subclass): an
/// `INSTANCE` singleton whose `get()` does `invokestatic <facade>.getFoo()` (no receiver), and — for
/// a `var` — a `set(Object)` doing `invokestatic <facade>.setFoo(v)`. The super ctor is the 4-arg
/// `(Class, String, String, int)` form, flagged top-level when a package owns the property.
/// `owner_internal = None` is the facade sentinel (the declaring file class, unknown until emit).
fn emit_toplevel_prop_ref_class(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    pr: &krusty::ir::PropRef,
    realization: &crate::property_references::PropertyReferenceRealization,
    facade: &str,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    let owner = pr.owner_or_facade(facade);
    let call_owner = pr.call_owner().unwrap_or_else(|| facade.to_string());
    // The accessors of an interface's static property are named by `InterfaceMethodref`s.
    let call_owner_is_interface = StaticOwner::of(pr.call_owner_internal).is_interface(ir);
    let fq = c.fq_name();
    let superclass = c.superclass();
    let mut cw = property_reference_writer(ir, c, env, opts);

    let prop_jvm = ir_ty_to_jvm(&pr.prop_ty);
    let prop_desc = type_descriptor(prop_jvm);
    // A receiverless accessor's descriptor is its property's own type. The PropRef's recorded
    // descriptor is not it: for a companion-block or access-bridged property that descriptor names
    // the owner it is called with, which this reference does not pass.
    //
    // A VALUE-CLASS-typed one is the exception, and the only one: its accessors exchange the
    // class's CARRIER, which is what the reference realization recorded on this exact target. The
    // boxed convention this path used to keep named `getTopLevel()LZ;` where the declaration is
    // `getTopLevel()I`.
    let carrier = realization.boxed_value_class.is_some();
    // A property with bound contexts has its context-typed descriptor on the PropRef.
    let explicit_descriptor = carrier || !pr.context_types.is_empty();
    let contexts = BoundContexts {
        carrier: &fq,
        types: &pr.context_types,
        value_class_carriers: &realization.unboxed_context_value_classes,
    };
    let getter_desc = match (&pr.getter_descriptor, explicit_descriptor) {
        (Some(descriptor), true) => descriptor.clone(),
        _ => format!("(){prop_desc}"),
    };
    // The accessor returns the carrier the realization recorded beside that descriptor.
    let getter_jvm = if carrier {
        ir_ty_to_jvm(
            &realization
                .physical_getter_ret
                .expect("a carrier-realized getter records its physical return"),
        )
    } else {
        prop_jvm
    };
    // e.g. "getFoo()LBox;". A bridged private property reflects the accessor it declares.
    let reflected_getter = if realization.bridged_getter.is_some() {
        &realization.declared_getter_name
    } else {
        &pr.getter_name
    };
    let signature = format!("{reflected_getter}{getter_desc}");

    // `<init>()V` (`<init>([Object)V` with bound contexts):
    // super([contexts,] owner.class, "name", "getName()desc", 1).
    let contextual = !pr.context_types.is_empty();
    let own_descriptor = if contextual {
        "([Ljava/lang/Object;)V"
    } else {
        "()V"
    };
    let own_slots = 1 + u16::from(contextual);
    seed_method_header(&mut cw, "<init>", own_descriptor);
    let mut ctor = CodeBuilder::new(own_slots);
    ctor.aload(0);
    if contextual {
        ctor.aload(1);
    }
    ctor.ldc_class(&owner, &mut cw);
    ctor.push_string(&pr.prop_name, &mut cw);
    ctor.push_string(&signature, &mut cw);
    ctor.push_int(i32::from(realization.package_owner), &mut cw);
    let sup = cw.methodref(
        &superclass,
        "<init>",
        if contextual {
            "([Ljava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V"
        } else {
            "(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V"
        },
    );
    ctor.invokespecial(sup, 4 + i32::from(contextual), 0);
    ctor.ret_void();
    // Public in an inline function's scope, whose callers construct the class from anywhere.
    if super::enclosure::in_inline_function_scope(ir, c) {
        env.run
            .finish_code::<0x0001>(&mut cw, "<init>", own_descriptor, &mut ctor, own_slots);
    } else {
        env.run
            .finish_code::<0x0000>(&mut cw, "<init>", own_descriptor, &mut ctor, own_slots);
    }
    let bound_contexts: &[(&str, &str)] = if contextual {
        &[(
            function_reference_invoke::CONTEXT_ARGUMENTS_PARAMETER_NAME,
            "[Ljava/lang/Object;",
        )]
    } else {
        &[]
    };
    let locals =
        function_reference_invoke::reference_constructor_locals(&mut cw, &fq, bound_contexts);
    cw.set_method_debug("<init>", own_descriptor, None, &locals);

    // `get()Object`: a compile-time constant directly, otherwise
    // `invokestatic <facade>.getName()`. Boxed if primitive.
    if let Some(get) = pr.get {
        // A spliced getter's body is the carrier's own `get`.
        emit_method(
            ir,
            get,
            MethodSlot {
                static_owner: StaticOwner::Class(c.fq_name),
                instance: true,
            },
            &c.fq_name(),
            facade,
            &mut cw,
            env,
        );
    } else {
        seed_method_header(&mut cw, "get", "()Ljava/lang/Object;");
        let mut get = CodeBuilder::new(1);
        if let Some(constant) = realization.getter_constant.as_ref() {
            if realization.getter_constant_line != 0 {
                get.mark_line(realization.getter_constant_line);
            }
            constant_emission::emit(constant, &mut get, &mut cw);
            // The return follows the value and precedes its boxing.
            if realization.getter_constant_line != 0 && c.decl_line != 0 {
                get.mark_line(c.decl_line);
            }
        } else {
            contexts.emit(&mut cw, &mut get);
            let gref = if call_owner_is_interface {
                cw.interface_methodref(&call_owner, &pr.getter_name, &getter_desc)
            } else {
                cw.methodref(&call_owner, &pr.getter_name, &getter_desc)
            };
            get.invokestatic(gref, contexts.words(), slot_words(getter_jvm) as i32);
        }
        if carrier {
            box_property_reference_value(
                &mut cw,
                &mut get,
                pr,
                realization.boxed_value_class,
                getter_jvm,
            );
        } else if prop_jvm.is_jvm_scalar() {
            box_prim_free(
                &mut cw,
                &mut get,
                semantic_scalar_adapter(pr.prop_ty, prop_jvm),
            );
        }
        get.areturn();
        env.run
            .finish_code::<0x0001>(&mut cw, "get", "()Ljava/lang/Object;", &mut get, 1);
        attach_accessor_debug(&mut cw, c, "get", "()Ljava/lang/Object;", &[]);
    }

    // `set(Object)V` (a `var`): invokestatic <facade>.setName(v) after casting/unboxing the argument.
    if pr.mutable {
        // The NAME is always the one the reference recorded, exactly as the getter's is: the
        // realization that chose it is the only thing that knows a `@JvmName`, an access bridge or
        // a value-class mangle. Only the DESCRIPTOR depends on whether the accessors exchange the
        // carrier. Pairing the two made a boxed-storage value-class property — `var x: Z?`, whose
        // setter still mangles because its PARAMETER does — fall back to the plain spelling and
        // name a method the facade does not declare.
        let setter = pr
            .setter_name
            .clone()
            .unwrap_or_else(|| property_setter_name(&pr.prop_name));
        let setter_desc = match (&pr.setter_descriptor, explicit_descriptor) {
            (Some(descriptor), true) => descriptor.clone(),
            _ => format!("({prop_desc})V"),
        };
        let setter_jvm = if carrier {
            ir_ty_to_jvm(
                &realization
                    .physical_setter_value
                    .expect("a carrier-realized setter records its physical value type"),
            )
        } else {
            prop_jvm
        };
        seed_method_header(&mut cw, "set", "(Ljava/lang/Object;)V");
        let mut set = CodeBuilder::new(2);
        contexts.emit(&mut cw, &mut set);
        set.aload(1);
        if carrier {
            // The argument arrives as the BOXED value class through the erased `set(Object)`; the
            // accessor takes the carrier.
            if let Some(value_class) = realization.boxed_value_class {
                let owner = value_class.render();
                let cref = cw.class_ref(&owner);
                set.checkcast(cref);
                let unbox = cw.methodref(
                    &owner,
                    "unbox-impl",
                    &format!("(){}", type_descriptor(setter_jvm)),
                );
                value_class_boundary_conversion(
                    &mut cw,
                    &mut set,
                    pr.prop_ty.is_nullable(),
                    |_, set| set.invokevirtual(unbox, 0, slot_words(setter_jvm) as i32),
                );
            }
        } else if prop_jvm.is_jvm_scalar() {
            let adapter = semantic_scalar_adapter(pr.prop_ty, prop_jvm);
            unbox_prim_from(&mut cw, &mut set, Ty::obj("java/lang/Object"), adapter);
        } else if let Some(internal) = checkcast_internal(prop_jvm) {
            let cref = cw.class_ref(&internal);
            set.checkcast(cref);
        }
        let sref = if call_owner_is_interface {
            cw.interface_methodref(&call_owner, &setter, &setter_desc)
        } else {
            cw.methodref(&call_owner, &setter, &setter_desc)
        };
        set.invokestatic(sref, contexts.words() + slot_words(setter_jvm) as i32, 0);
        set.ret_void();
        env.run
            .finish_code::<0x0001>(&mut cw, "set", "(Ljava/lang/Object;)V", &mut set, 2);
        attach_accessor_debug(&mut cw, c, "set", "(Ljava/lang/Object;)V", &["value"]);
    }

    // A carrier with bound contexts is constructed per use; it has no singleton.
    if pr.context_types.is_empty() {
        emit_singleton_instance_clinit(env.run, &mut cw, &fq);
        // kotlinc visits a carrier's fields after its methods.
        add_singleton_instance_field(&mut cw, &fq);
    }
    super::metadata_policy::finish_reference_class(cw, env, ir, c)
}

/// kotlinc's header for a property-reference carrier: a synthetic final class, enclosed by the
/// scope the reference is written in, with an inner-only `InnerClasses` row for itself and each
/// class it names.
fn property_reference_writer(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> ClassWriter {
    let mut cw = new_registered_writer(env, &c.fq_name(), &c.superclass(), opts);
    let public = u16::from(super::inline_class_is_public(
        ir,
        c.enclosure,
        super::enclosure::in_inline_function_scope(ir, c),
    ));
    cw.set_access(0x1000 | 0x0010 | 0x0020 | public); // SYNTHETIC | FINAL | SUPER
    super::enclosure::enclose_class(env, c, &mut cw);
    cw
}

/// A `get`/`set` override's debug tables: its whole body is the reference's line, and its locals
/// are `this` followed by the erased parameters under kotlinc's generated names.
fn attach_accessor_debug(
    cw: &mut ClassWriter,
    c: &krusty::ir::IrClass,
    name: &str,
    descriptor: &str,
    parameters: &[&str],
) {
    let parameters = parameters
        .iter()
        .map(|name| (*name, "Ljava/lang/Object;"))
        .collect::<Vec<_>>();
    let locals =
        function_reference_invoke::reference_constructor_locals(cw, &c.fq_name(), &parameters);
    let line = (c.decl_line != 0).then_some((0, c.decl_line));
    cw.set_method_debug(name, descriptor, line, &locals);
}

/// A method's name and descriptor intern before its code, as a writer visiting the method first
/// does.
fn seed_method_header(cw: &mut ClassWriter, name: &str, descriptor: &str) {
    cw.seed_utf8(name);
    cw.seed_utf8(descriptor);
}
