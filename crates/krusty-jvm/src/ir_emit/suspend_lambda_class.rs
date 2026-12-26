//! The class kotlinc writes for a suspend lambda (`SuspendLambdaLowering`, then `ClassCodegen`).
//!
//! The lambda extends `SuspendLambda`, implements its `FunctionN` and is its own continuation.
//! Its members, in kotlinc's order: the constructor over the captured values and the completion,
//! `invokeSuspend` (the lambda's body, which kotlinc's coroutine transformer turns into the state
//! machine when the class is written), `create` for a lambda of at most one parameter, the typed
//! `invoke`, and the erased `FunctionN.invoke` bridge to it. A fresh copy of the lambda, built by
//! `create` or inline in `invoke`, keeps each parameter the body reads in its field.

use super::*;
use crate::suspend::cps::SuspendLambdaMember;
use crate::suspend::SuspendLambdaClass;
use krusty::types::TyKind;

const CONTINUATION: &str = "kotlin/coroutines/Continuation";
const CONTINUATION_DESC: &str = "Lkotlin/coroutines/Continuation;";
const OBJECT_DESC: &str = "Ljava/lang/Object;";
const INVOKE_SUSPEND_DESC: &str = "(Ljava/lang/Object;)Ljava/lang/Object;";

/// A field of the lambda class, as the members that read and write it spell it.
struct Field {
    name: String,
    descriptor: String,
    ty: Ty,
    private: bool,
}

/// One of the lambda's own parameters: its semantic and physical types, and its field when the
/// body reads it.
struct Parameter {
    semantic: Ty,
    physical: Ty,
    field: Option<Field>,
    /// How the erased `FunctionN.invoke` and `create` receive the parameter.
    erased: Erased,
}

/// The form a parameter takes in an erased `Object` slot, relative to its physical type.
#[derive(Clone, Copy)]
enum Erased {
    /// The box of a value class the parameter physically carries unboxed (`IC` over `String`).
    CarriedValueClass(TypeName),
    /// A value class's box, which is the parameter's physical type too (`BI?` over `int`).
    ValueClassBox(TypeName),
    /// Any other type: the physical type itself, or its primitive's wrapper.
    Physical,
}

impl Erased {
    fn of(ir: &IrFile, semantic: Ty, physical: Ty) -> Erased {
        let Some(class) = semantic.non_null().obj_internal() else {
            return Erased::Physical;
        };
        let value_class = ir.is_value_class_name(class) || semantic.non_null().is_unsigned();
        if !value_class
            || physical.is_jvm_scalar() && !crate::value_classes::is_boxed_value_class(ir, class)
        {
            return Erased::Physical;
        }
        if physical.non_null().kotlin_class_internal() == Some(class) {
            Erased::ValueClassBox(class)
        } else {
            Erased::CarriedValueClass(class)
        }
    }
}

impl Parameter {
    /// Convert the erased `Object` on the stack to the parameter's physical type.
    fn convert_from_erased(&self, cw: &mut ClassWriter, code: &mut CodeBuilder) {
        if let Erased::CarriedValueClass(value_class) = self.erased {
            emit_value_class_unbox_adapter(
                cw,
                code,
                value_class,
                self.physical,
                self.semantic.is_nullable(),
            );
        } else if let Erased::ValueClassBox(value_class) = self.erased {
            let class = cw.class_ref(&value_class.render());
            code.checkcast(class);
        } else if self.physical.is_jvm_scalar() {
            unbox_prim_from(
                cw,
                code,
                Ty::obj("java/lang/Object"),
                semantic_scalar_adapter(self.semantic, self.physical),
            );
        } else if let Some(internal) = checkcast_internal(self.physical) {
            let class = cw.class_ref(&internal);
            code.checkcast(class);
        }
    }

    /// Box the physical value on the stack for `create`'s erased `Object` parameter.
    /// Whether `create` converts the `Object` it receives before storing it: kotlinc stores any
    /// other reference unchecked.
    fn converted_by_create(&self) -> bool {
        !matches!(self.erased, Erased::Physical) || self.physical.is_jvm_scalar()
    }

    fn convert_to_erased(&self, cw: &mut ClassWriter, code: &mut CodeBuilder) {
        if let Erased::CarriedValueClass(value_class) = self.erased {
            emit_value_class_box_adapter(
                cw,
                code,
                value_class,
                self.physical,
                self.semantic.is_nullable(),
            );
        } else if self.physical.is_jvm_scalar() {
            box_prim_free(
                cw,
                code,
                semantic_scalar_adapter(self.semantic, self.physical),
            );
        }
    }
}

/// A captured value's field.
struct Capture {
    field: Field,
    /// The semantic captured type, retained independently from the field's physical descriptor so
    /// its generic `Signature` never has to be recovered from a parallel class-field table.
    semantic: Ty,
}

/// The facts every member of the class is written from.
struct Shape {
    class: String,
    superclass: String,
    captures: Vec<Capture>,
    parameters: Vec<Parameter>,
    /// The lambda's result, as its continuation's type argument.
    result: Ty,
    /// The `FunctionN` arity: the parameters and the continuation.
    arity: u8,
    /// The typed `invoke`'s JVM name: mangled when a parameter is a value class.
    invoke_name: String,
}

impl Shape {
    fn new(ir: &IrFile, c: &krusty::ir::IrClass, lambda: &SuspendLambdaClass) -> Shape {
        let field = |index: u32| {
            let field = &c.fields[index as usize];
            Field {
                name: field.name.clone(),
                descriptor: ir_type_desc(&field.ty),
                ty: jvm_value_ty(&field.ty),
                private: field.is_private(),
            }
        };
        let TyKind::Fun(signature) = lambda.function_type.non_null().kind() else {
            unreachable!("a suspend lambda has a function type")
        };
        let parameters = lambda
            .parameters
            .iter()
            .enumerate()
            .map(|(index, &(ty, stored))| {
                // A parameter never has a `void` type: a `Unit` one is the `Unit` object.
                let [physical] = jvm_tys(&[ty])[..] else {
                    unreachable!("one type maps to one JVM type")
                };
                let semantic = signature.params.get(index).copied().unwrap_or(ty);
                let erased = Erased::of(ir, semantic, physical);
                Parameter {
                    semantic: if semantic == Ty::Unit {
                        physical
                    } else {
                        semantic
                    },
                    physical,
                    field: stored.map(field),
                    erased,
                }
            })
            .collect::<Vec<_>>();
        let semantic_parameters = parameters
            .iter()
            .map(|parameter| parameter.semantic)
            .collect::<Vec<_>>();
        let invoke_name =
            crate::value_classes::suspend_lambda_invoke_name(ir, &semantic_parameters);
        Shape {
            class: c.fq_name(),
            superclass: c.superclass.render(),
            captures: lambda
                .captures
                .iter()
                .map(|capture| Capture {
                    field: field(capture.field),
                    semantic: capture.ty,
                })
                .collect(),
            arity: u8::try_from(parameters.len() + 1)
                .expect("a suspend lambda's arity fits its FunctionN"),
            parameters,
            result: signature.ret,
            invoke_name,
        }
    }

    /// The physical parameters of `member`, each with its descriptor, in descriptor order.
    fn physical_parameters(&self, member: SuspendLambdaMember) -> Vec<(Ty, String)> {
        let object = || (Ty::obj("java/lang/Object"), OBJECT_DESC.to_string());
        let leading: Vec<(Ty, String)> = match member {
            SuspendLambdaMember::Constructor => self
                .captures
                .iter()
                .map(|capture| (capture.field.ty, capture.field.descriptor.clone()))
                .collect(),
            SuspendLambdaMember::Create => self
                .parameters
                .first()
                .map(|_| object())
                .into_iter()
                .collect(),
            SuspendLambdaMember::Invoke => self
                .parameters
                .iter()
                .map(|parameter| (parameter.physical, type_descriptor(parameter.physical)))
                .collect(),
        };
        leading
            .into_iter()
            .chain(std::iter::once((
                Ty::obj(CONTINUATION),
                CONTINUATION_DESC.to_string(),
            )))
            .collect()
    }

    /// `member`'s local-variable table rows for `this` and its parameters: each parameter named
    /// from the identities the lambda's realization recorded, never from its position.
    fn parameter_locals(
        &self,
        ir: &IrFile,
        lambda: &SuspendLambdaClass,
        member: SuspendLambdaMember,
    ) -> Vec<(String, String, u16)> {
        let physical = self.physical_parameters(member);
        let types = physical.iter().map(|(ty, _)| *ty).collect::<Vec<_>>();
        let names = crate::parameter_names::suspend_lambda_member(
            ir,
            &lambda.member_parameters,
            member,
            &types,
        );
        let mut locals = vec![("this".to_string(), self.self_desc(), 0u16)];
        let mut slot = 1u16;
        for (name, (ty, descriptor)) in names.into_iter().zip(physical) {
            locals.push((name, descriptor, slot));
            slot += slot_words(ty);
        }
        locals
    }

    /// `member`'s `MethodParameters`, planned from the same recorded identities as its locals but
    /// independently of them.
    fn method_parameters(
        &self,
        ir: &IrFile,
        lambda: &SuspendLambdaClass,
        member: SuspendLambdaMember,
    ) -> Vec<(Option<String>, u16)> {
        let types = self
            .physical_parameters(member)
            .into_iter()
            .map(|(ty, _)| ty)
            .collect::<Vec<_>>();
        crate::method_parameters::suspend_lambda_member(
            ir,
            &lambda.member_parameters,
            member,
            &types,
        )
    }

    fn self_desc(&self) -> String {
        format!("L{};", self.class)
    }

    fn constructor_desc(&self) -> String {
        let captures: String = self
            .captures
            .iter()
            .map(|c| c.field.descriptor.as_str())
            .collect();
        format!("({captures}{CONTINUATION_DESC})V")
    }

    fn capture_words(&self) -> u16 {
        self.captures
            .iter()
            .map(|capture| slot_words(capture.field.ty))
            .sum()
    }

    fn has_create(&self) -> bool {
        self.parameters.len() <= 1
    }

    fn create_desc(&self) -> String {
        let value = if self.parameters.is_empty() {
            ""
        } else {
            OBJECT_DESC
        };
        format!("({value}{CONTINUATION_DESC}){CONTINUATION_DESC}")
    }

    fn invoke_desc(&self) -> String {
        let parameters: String = self
            .parameters
            .iter()
            .map(|parameter| type_descriptor(parameter.physical))
            .collect();
        format!("({parameters}{CONTINUATION_DESC}){OBJECT_DESC}")
    }
}

/// Write the class of the suspend lambda `c` realizes.
pub(super) fn emit_suspend_lambda_class(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    lambda: &SuspendLambdaClass,
    facade: &str,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    let shape = Shape::new(ir, c, lambda);
    let formatter = JvmSignatureFormatter::new(ir, env);
    // The `FunctionN` supertype's arguments are spelled in kotlinc's generic-argument mode: every
    // declaration-site variance below them is written, `Continuation<-List<+T>>` included, and
    // the `in` over `Any` is kept. `invoke`'s continuation is a parameter like any other.
    let supertype_continuation = match JvmSignatureFormatter::nothing_continuation(shape.result) {
        Some(continuation) => continuation.to_string(),
        None => format!(
            "L{CONTINUATION}<-{}>;",
            formatter
                .ty_at(&shape.result, Wildcards::Generic)
                .expect("a suspend lambda's result has a JVM signature")
        ),
    };
    let continuation = formatter
        .continuation(shape.result, Wildcards::Declared)
        .expect("a suspend lambda's result has a JVM signature");
    let class_signature = class_signature(&formatter, &shape, &supertype_continuation);
    let mut cw = new_registered_writer_generic(
        env,
        &shape.class,
        Some(&class_signature),
        &shape.superclass,
        opts,
    );
    cw.set_signature(&class_signature);
    let public_constructor = crate::inner_classes::suspend_lambda_has_public_constructor(ir, c);
    let visibility = u16::from(super::inline_class_is_public(
        ir,
        c.enclosure,
        public_constructor,
    ));
    cw.set_access(visibility | 0x0010 | 0x0020); // [PUBLIC |] FINAL | SUPER
    super::enclosure::enclose_class(env, c, &mut cw);
    let origin = super::enclosure::start_inline_body_source_map(
        ir,
        env.override_results,
        c,
        facade,
        &mut cw,
    );
    cw.add_interface(&jvm_function_interface(shape.arity));
    if let Some((owner, Some((name, descriptor)))) =
        origin.and_then(|origin| origin.declaration_enclosure)
    {
        cw.retain_replaced_enclosing_method(&owner, &name, &descriptor);
    }
    // kotlinc writes a class's fields after its methods, as the coroutine transformer adds the
    // spill fields ahead of them: `label`, the parameters' fields, then the captured values.
    cw.add_field_late(0x0000, "label", "I", None, None);
    for parameter in &shape.parameters {
        if let Some(field) = &parameter.field {
            let access = if field.private { 0x1002 } else { 0x1000 };
            cw.add_field_late(access, &field.name, &field.descriptor, None, None);
        }
    }
    // A captured value's field carries its type's generic `Signature`, as a shared cell's
    // `Ref$ObjectRef<T>` does.
    // A copy regenerated at an inline call has its captures added by descriptor: none is signed.
    let regenerated = is_regenerated_copy(ir, lambda);
    for Capture { field, semantic } in &shape.captures {
        let signature = parameterized_sig(&formatter, semantic).filter(|_| !regenerated);
        cw.add_field_late_sig(
            0x1010,
            &field.name,
            &field.descriptor,
            signature.as_deref(),
            None,
            None,
        );
    }

    emit_constructor(
        ir,
        &mut cw,
        &formatter,
        &shape,
        lambda,
        public_constructor,
        env,
    );
    emit_method(
        ir,
        lambda.invoke_suspend,
        MethodSlot {
            static_owner: StaticOwner::Class(c.fq_name),
            instance: true,
        },
        &shape.class,
        facade,
        &mut cw,
        env,
    );
    cw.set_method_debug(
        "invokeSuspend",
        INVOKE_SUSPEND_DESC,
        None,
        &[
            ("this".to_string(), shape.self_desc(), 0),
            ("$result".to_string(), OBJECT_DESC.to_string(), 1),
        ],
    );
    // A lambda that reads a `crossinline` capture keeps its marked body beside the machine, for a
    // call site that inlines the lambda into it to build its own machine over.
    let reads_crossinline = ir.class_id_by_name(c.fq_name_id()).is_some_and(|class| {
        crate::suspend_inline_functions::suspend_lambda_reads_crossinline_capture(ir, class, lambda)
    });
    if reads_crossinline {
        emit_placed_method(
            ir,
            lambda.invoke_suspend,
            MethodPlacement::ForInlineCopy {
                static_owner: StaticOwner::Class(c.fq_name),
                instance: true,
                singleton: None,
                kind: crate::suspend_inline_functions::ForInlineCopy::SuspendLambda,
            },
            &shape.class,
            facade,
            &mut cw,
            env,
        );
    }
    if shape.has_create() {
        emit_create(ir, &mut cw, &shape, lambda, env);
    }
    emit_invoke(ir, &mut cw, &formatter, &shape, lambda, &continuation, env);
    // The local functions and lambdas the body declares are lifted out of `invokeSuspend` into
    // this class, after the members the class was declared with and before the bridge a later
    // lowering adds: private statics, in kotlinc's lifting order. A lambda's metafactory handle
    // names its method here; a continuation generated while emitting one re-enters through the
    // access bridge emitted on this same writer.
    let mut lifted = c
        .methods
        .iter()
        .copied()
        .filter(|&method| method != lambda.invoke_suspend)
        .collect::<Vec<_>>();
    super::member_schedule::order_lifted_functions(ir, &mut lifted);
    for method in lifted {
        emit_method(
            ir,
            method,
            MethodSlot {
                static_owner: StaticOwner::Class(c.fq_name),
                instance: false,
            },
            &shape.class,
            facade,
            &mut cw,
            env,
        );
    }
    emit_bridge(ir, env.run, &mut cw, &shape, lambda);
    // A continuation may have been built before JVM lambda placement attached its private static
    // helper to this class. Its exact function identity now resolves through the physical-owner
    // table, and the cross-class re-entry therefore needs the same synthetic accessor ordinary
    // classifier emission writes on the declaration owner.
    static_accessors::emit(
        ir,
        env.run,
        &env.run.static_accessor_plan.borrow(),
        StaticOwner::Class(c.fq_name),
        facade,
        c.decl_start_line.max(c.decl_line),
        &mut cw,
    );
    // A lambda class is local to the scope it was written in, unless an inline function's.
    let (d1, d2) = match lambda_metadata(ir, lambda, &formatter) {
        Ok(metadata) => metadata,
        Err(error) => {
            env.run.set_emit_error(error);
            return Vec::new();
        }
    };
    cw.set_kotlin_metadata(
        3,
        opts.metadata_stamp(),
        super::metadata_policy::lambda_class_xi(ir, c.enclosure),
        &d1,
        &d2,
    );
    env.run.finish_class(cw)
}

/// The lambda's function, which kotlinc records in the class's `@Metadata` for reflection: its
/// receiver, value parameters and result, without its context parameters.
fn lambda_metadata(
    ir: &IrFile,
    lambda: &SuspendLambdaClass,
    formatter: &JvmSignatureFormatter<'_>,
) -> Result<(Vec<String>, Vec<String>), String> {
    let function_type = super::class_lambda_reflection::approximate_unpublished_type_parameters(
        lambda.function_type,
        &lambda.type_parameters,
    );
    let TyKind::Fun(signature) = function_type.non_null().kind() else {
        unreachable!("a suspend lambda has a function type")
    };
    let own = &signature.params[signature.context_count..];
    let (receiver, values) = match signature.has_receiver {
        true => (Some(own[0]), &own[1..]),
        false => (None, own),
    };
    assert_eq!(
        values.len(),
        lambda.metadata_names.len(),
        "a suspend lambda names each value parameter of its function type"
    );
    let parameters: Vec<(&str, Ty)> = lambda
        .metadata_names
        .iter()
        .map(String::as_str)
        .zip(values.iter().copied())
        .collect();
    let local_classifiers = krusty::metadata::local_classifiers::names(ir);
    let enum_entry_bodies = krusty::metadata::local_classifiers::enum_entry_bodies(ir);
    let anonymous_classifiers = krusty::metadata::local_classifiers::anonymous_names(ir);
    let approximate_intersection = |ty| formatter.declaration_approximation(ty);
    let classifier_application = |classifier| formatter.classifier_application(classifier);
    let (bytes, strings) = krusty::metadata::lambda_function::build(
        &krusty::metadata::lambda_function::LambdaFunction {
            function_name: krusty::metadata::lambda_function::function_name(lambda.form),
            jvm_method: None,
            explicit_suspend: lambda.explicit_suspend,
            receiver,
            parameters: &parameters,
            result: signature.ret,
            type_parameters: &lambda.type_parameters,
            local_classifiers: &local_classifiers,
            enum_entry_bodies: &enum_entry_bodies,
            anonymous_classifiers: &anonymous_classifiers,
            intersection_approximation: &approximate_intersection,
            classifier_applications: &classifier_application,
        },
    )?;
    Ok((
        krusty::metadata::encoding::bytes_to_strings(&bytes),
        strings,
    ))
}

/// `SuspendLambda` and the lambda's `FunctionN` over its parameters, its `continuation` and
/// `Object`.
fn class_signature(formatter: &JvmSignatureFormatter, shape: &Shape, continuation: &str) -> String {
    let mut signature = format!(
        "L{};L{}<",
        shape.superclass,
        jvm_function_interface(shape.arity)
    );
    if is_high_arity_function(shape.arity) {
        signature.push_str(OBJECT_DESC);
        signature.push_str(">;");
        return signature;
    }
    for parameter in &shape.parameters {
        signature.push_str(
            &formatter
                .ty_at(&parameter.semantic, Wildcards::Generic)
                .expect("a suspend lambda's parameter has a JVM signature"),
        );
    }
    signature.push_str(&format!("{continuation}{OBJECT_DESC}>;"));
    signature
}

/// Whether the class is a copy of a suspend lambda regenerated at an inline call, which consumed an
/// inline capture.
fn is_regenerated_copy(ir: &IrFile, lambda: &SuspendLambdaClass) -> bool {
    ir.specialized_functions
        .get(&lambda.invoke_suspend)
        .is_some_and(|specialization| specialization.consumed_inline_capture)
}

/// `<init>(captures…, Continuation)`: store each captured value, then call
/// `SuspendLambda(arity, completion)`. `-java-parameters` reflects each capture under its field's
/// name, compiler-generated, also where the local-variable table calls it `$receiver`.
fn emit_constructor(
    ir: &IrFile,
    cw: &mut ClassWriter,
    formatter: &JvmSignatureFormatter,
    shape: &Shape,
    lambda: &SuspendLambdaClass,
    public: bool,
    env: &EmitEnv,
) {
    let descriptor = shape.constructor_desc();
    let mut signature = String::from("(");
    for capture in &lambda.captures {
        signature.push_str(
            &formatter
                .method_ty(&capture.ty, Wildcards::Declared)
                .expect("a captured value has a JVM signature"),
        );
    }
    signature.push_str(&format!("L{CONTINUATION}<-{}>;)V", shape.self_desc()));
    let reflected = if env.java_parameters {
        shape.method_parameters(ir, lambda, SuspendLambdaMember::Constructor)
    } else {
        Vec::new()
    };
    let signature = (!is_regenerated_copy(ir, lambda)).then_some(signature);
    seed_header(cw, "<init>", &descriptor, signature.as_deref(), &reflected);
    let completion = 1 + shape.capture_words();
    let mut code = CodeBuilder::new(completion + 1);
    let mut slot = 1u16;
    for Capture { field, .. } in &shape.captures {
        code.aload(0);
        load(field.ty, slot, &mut code);
        let reference = cw.fieldref(&shape.class, &field.name, &field.descriptor);
        code.putfield(reference, slot_words(field.ty) as i32);
        slot += slot_words(field.ty);
    }
    code.aload(0);
    code.push_int(i32::from(shape.arity), cw);
    code.aload(completion);
    let super_constructor = cw.methodref(
        &shape.superclass,
        "<init>",
        "(ILkotlin/coroutines/Continuation;)V",
    );
    code.invokespecial(super_constructor, 2, 0);
    code.ret_void();
    let locals = shape.parameter_locals(ir, lambda, SuspendLambdaMember::Constructor);
    cw.reserve_method_lvt(&locals);
    if public {
        env.run.finish_code_sig::<0x0001>(
            cw,
            "<init>",
            &descriptor,
            &mut code,
            completion + 1,
            signature.as_deref(),
        );
    } else {
        env.run.finish_code_sig::<0x0000>(
            cw,
            "<init>",
            &descriptor,
            &mut code,
            completion + 1,
            signature.as_deref(),
        );
    }
    cw.set_method_debug("<init>", &descriptor, None, &locals);
    cw.set_method_parameters("<init>", &descriptor, &reflected);
}

/// Intern a member's header in ASM's visit order: name, descriptor, `Signature`, then the
/// `MethodParameters` names `visitParameter` interns before the body.
fn seed_header(
    cw: &mut ClassWriter,
    name: &str,
    descriptor: &str,
    signature: Option<&str>,
    reflected: &[crate::method_parameters::MethodParameter],
) {
    cw.seed_utf8(name);
    cw.seed_utf8(descriptor);
    for text in signature
        .into_iter()
        .chain(reflected.iter().filter_map(|(name, _)| name.as_deref()))
    {
        cw.seed_utf8(text);
    }
}

/// `new Self(captures…, completion)`, left on the stack: the fresh copy `create` and `invoke`
/// start from.
fn construct_copy(cw: &mut ClassWriter, code: &mut CodeBuilder, shape: &Shape, completion: u16) {
    let class = cw.class_ref(&shape.class);
    code.new_obj(class);
    code.dup();
    for Capture { field, .. } in &shape.captures {
        code.aload(0);
        let reference = cw.fieldref(&shape.class, &field.name, &field.descriptor);
        code.getfield(reference, slot_words(field.ty) as i32);
    }
    code.aload(completion);
    let constructor = cw.methodref(&shape.class, "<init>", &shape.constructor_desc());
    code.invokespecial(constructor, shape.capture_words() as i32 + 1, 0);
}

/// Store the value on top of the stack into the copy in `copy`'s parameter field: `load` pushes
/// it after the copy.
fn store_parameter(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    shape: &Shape,
    copy: u16,
    field: &Field,
    load: impl FnOnce(&mut ClassWriter, &mut CodeBuilder),
) {
    code.aload(copy);
    load(cw, code);
    let reference = cw.fieldref(&shape.class, &field.name, &field.descriptor);
    code.putfield(reference, slot_words(field.ty) as i32);
}

/// `create([Object value,] Continuation)`: a fresh copy of the lambda with its parameter stored,
/// as a `Continuation<Unit>`.
fn emit_create(
    ir: &IrFile,
    cw: &mut ClassWriter,
    shape: &Shape,
    lambda: &SuspendLambdaClass,
    env: &EmitEnv,
) {
    let descriptor = shape.create_desc();
    let parameter = shape.parameters.first();
    let signature = format!(
        "({}L{CONTINUATION}<*>;)L{CONTINUATION}<Lkotlin/Unit;>;",
        if parameter.is_some() { OBJECT_DESC } else { "" }
    );
    let reflected = if env.java_parameters {
        shape.method_parameters(ir, lambda, SuspendLambdaMember::Create)
    } else {
        Vec::new()
    };
    seed_header(cw, "create", &descriptor, Some(&signature), &reflected);
    let completion = 1 + u16::from(parameter.is_some());
    let copy = completion + 1;
    let mut code = CodeBuilder::new(copy);
    construct_copy(cw, &mut code, shape, completion);
    if let Some(parameter) = parameter.filter(|parameter| parameter.field.is_some()) {
        let field = parameter.field.as_ref().expect("filtered on its field");
        code.astore(copy);
        store_parameter(cw, &mut code, shape, copy, field, |cw, code| {
            code.aload(1);
            if parameter.converted_by_create() {
                parameter.convert_from_erased(cw, code);
            }
        });
        code.aload(copy);
    }
    let continuation = cw.class_ref(CONTINUATION);
    code.checkcast(continuation);
    code.areturn();
    let locals = shape.parameter_locals(ir, lambda, SuspendLambdaMember::Create);
    cw.reserve_method_lvt(&locals);
    let max_locals = if parameter.is_some_and(|parameter| parameter.field.is_some()) {
        copy + 1
    } else {
        copy
    };
    env.run.finish_code_sig::<0x0011>(
        cw,
        "create",
        &descriptor,
        &mut code,
        max_locals,
        Some(&signature),
    );
    cw.set_method_debug("create", &descriptor, None, &locals);
    cw.set_method_parameters("create", &descriptor, &reflected);
}

/// The typed `invoke(parameters…, Continuation)`: start a fresh copy of the lambda with `Unit`.
/// With `create`, the copy is `create`'s; otherwise it is built and filled in place.
fn emit_invoke(
    ir: &IrFile,
    cw: &mut ClassWriter,
    formatter: &JvmSignatureFormatter,
    shape: &Shape,
    lambda: &SuspendLambdaClass,
    continuation: &str,
    env: &EmitEnv,
) {
    let descriptor = shape.invoke_desc();
    let mut signature = String::from("(");
    for parameter in &shape.parameters {
        signature.push_str(
            &formatter
                .method_ty(&parameter.semantic, Wildcards::Declared)
                .expect("a suspend lambda's parameter has a JVM signature"),
        );
    }
    signature.push_str(&format!("{continuation}){OBJECT_DESC}"));
    // A raw continuation (a `Nothing?` result) over raw parameters spells the descriptor back, and
    // such a `Signature` is omitted.
    let signature = (signature != descriptor).then_some(signature);
    let reflected = if env.java_parameters {
        shape.method_parameters(ir, lambda, SuspendLambdaMember::Invoke)
    } else {
        Vec::new()
    };
    seed_header(
        cw,
        &shape.invoke_name,
        &descriptor,
        signature.as_deref(),
        &reflected,
    );
    let mut slots = Vec::with_capacity(shape.parameters.len());
    let mut completion = 1u16;
    for parameter in &shape.parameters {
        slots.push(completion);
        completion += slot_words(parameter.physical);
    }
    let copy = completion + 1;
    let mut code = CodeBuilder::new(copy);
    let max_locals = if shape.has_create() {
        code.aload(0);
        if let (Some(parameter), Some(&slot)) = (shape.parameters.first(), slots.first()) {
            load(parameter.physical, slot, &mut code);
            parameter.convert_to_erased(cw, &mut code);
        }
        code.aload(completion);
        let create = cw.methodref(&shape.class, "create", &shape.create_desc());
        code.invokevirtual(create, 1 + shape.parameters.len() as i32, 1);
        let class = cw.class_ref(&shape.class);
        code.checkcast(class);
        copy
    } else {
        construct_copy(cw, &mut code, shape, completion);
        code.astore(copy);
        for (parameter, &slot) in shape.parameters.iter().zip(&slots) {
            if let Some(field) = &parameter.field {
                store_parameter(cw, &mut code, shape, copy, field, |_, code| {
                    load(parameter.physical, slot, code)
                });
            }
        }
        code.aload(copy);
        copy + 1
    };
    let unit = cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
    code.getstatic(unit, 1);
    let invoke_suspend = cw.methodref(&shape.class, "invokeSuspend", INVOKE_SUSPEND_DESC);
    code.invokevirtual(invoke_suspend, 1, 1);
    code.areturn();
    let locals = shape.parameter_locals(ir, lambda, SuspendLambdaMember::Invoke);
    cw.reserve_method_lvt(&locals);
    env.run.finish_code_sig::<0x0011>(
        cw,
        &shape.invoke_name,
        &descriptor,
        &mut code,
        max_locals,
        signature.as_deref(),
    );
    cw.set_method_debug(&shape.invoke_name, &descriptor, None, &locals);
    cw.set_method_parameters(&shape.invoke_name, &descriptor, &reflected);
}

/// The erased `FunctionN.invoke(Object…)` bridge to the typed `invoke`. Its parameters are the
/// typed `invoke`'s recorded `FunctionN` values, erased.
fn emit_bridge(
    ir: &IrFile,
    run: &EmitRun,
    cw: &mut ClassWriter,
    shape: &Shape,
    lambda: &SuspendLambdaClass,
) {
    let descriptor = jvm_function_invoke_descriptor(shape.arity);
    let high_arity = is_high_arity_function(shape.arity);
    cw.seed_utf8("invoke");
    cw.seed_utf8(&descriptor);
    let locals_count = if high_arity {
        2
    } else {
        1 + u16::from(shape.arity)
    };
    let mut code = CodeBuilder::new(locals_count);
    if high_arity {
        super::function_reference_invoke::check_argument_count(
            cw,
            &mut code,
            usize::from(shape.arity),
        );
    }
    code.aload(0);
    for (index, parameter) in shape.parameters.iter().enumerate() {
        if high_arity {
            super::function_reference_invoke::load_erased_function_argument(
                cw, &mut code, true, index,
            );
        } else {
            code.aload(1 + index as u16);
        }
        parameter.convert_from_erased(cw, &mut code);
    }
    if high_arity {
        super::function_reference_invoke::load_erased_function_argument(
            cw,
            &mut code,
            true,
            shape.parameters.len(),
        );
    } else {
        code.aload(locals_count - 1);
    }
    let continuation = cw.class_ref(CONTINUATION);
    code.checkcast(continuation);
    let argument_words: u16 = shape
        .parameters
        .iter()
        .map(|parameter| slot_words(parameter.physical))
        .sum::<u16>()
        + 1;
    let invoke = cw.methodref(&shape.class, &shape.invoke_name, &shape.invoke_desc());
    code.invokevirtual(invoke, argument_words as i32, 1);
    code.areturn();
    if high_arity {
        run.finish_code::<0x1051>(cw, "invoke", &descriptor, &mut code, locals_count);
    } else {
        run.finish_code::<0x1041>(cw, "invoke", &descriptor, &mut code, locals_count);
    }
    let locals = if high_arity {
        vec![
            ("this".to_string(), shape.self_desc(), 0u16),
            ("args".to_string(), "[Ljava/lang/Object;".to_string(), 1u16),
        ]
    } else {
        let erased = vec![Ty::obj("java/lang/Object"); usize::from(shape.arity)];
        let names = crate::parameter_names::suspend_lambda_member(
            ir,
            &lambda.member_parameters,
            SuspendLambdaMember::Invoke,
            &erased,
        );
        std::iter::once(("this".to_string(), shape.self_desc(), 0u16))
            .chain(
                names
                    .into_iter()
                    .zip(1u16..)
                    .map(|(name, slot)| (name, OBJECT_DESC.to_string(), slot)),
            )
            .collect::<Vec<_>>()
    };
    cw.set_method_debug("invoke", &descriptor, None, &locals);
}
