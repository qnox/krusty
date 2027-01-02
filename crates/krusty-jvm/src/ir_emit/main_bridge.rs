//! kotlinc's launcher bridge for a parameterless `fun main()`.
//!
//! The JVM launcher looks for `main([Ljava/lang/String;)V`; the no-argument form is only recognized
//! by JEP 445 (Java 21+ preview, final in 25). When the frontend selected a parameterless `main()`
//! as its unit's entry point, kotlinc therefore adds a synthetic `main(String[])` that calls it, so
//! the output runs on any JVM. The frontend's selection already prefers a declared
//! `main(args: Array<String>)`; the bridge additionally never duplicates a facade method that
//! already has the launcher's JVM signature, such as an `Array<String?>` parameter, an
//! `Array<String>.main()` extension, or a `@JvmName("main")` function taking the arguments.
//! A `suspend fun main` always needs one, since the launcher cannot start a suspend function:
//! kotlinc's `JvmMainLowering` hands `kotlin.coroutines.jvm.internal.runSuspend` an instance of a
//! generated function-object class, whose `invoke(completion)` calls the declared `main` as a
//! suspend tail call. The class is numbered after every unnamed class of the declared `main`, and
//! keeps the program's arguments in a field when `main` takes them.

use super::*;
use krusty::ir::{IrLocalClassOwner, MainEntryParameters};

const LAUNCHER_NAME: &str = "main";
const LAUNCHER_DESCRIPTOR: &str = "([Ljava/lang/String;)V";

/// The launcher bridge a facade still owes, or none when it needs none or has emitted it.
///
/// kotlinc appends the bridge to the file's declarations: it follows every declared function and
/// precedes the lifted lambdas and local functions, which have no source order.
pub(super) struct PendingMainBridge {
    bridge: Option<MainBridge>,
    /// The launcher of the emitted bridge, whose class is still to be written.
    launcher: Option<SuspendMain>,
}

impl PendingMainBridge {
    pub(super) fn plan(ir: &IrFile, env: &EmitEnv, facade: &str, facade_functions: &[u32]) -> Self {
        PendingMainBridge {
            bridge: MainBridge::plan(ir, env, facade, facade_functions),
            launcher: None,
        }
    }

    /// The class the emitted bridge of a `suspend fun main` instantiates.
    pub(super) fn launcher_class(
        &self,
        ir: &IrFile,
        facade: &str,
        env: &EmitEnv,
        opts: &EmitOptions,
    ) -> Option<(String, Vec<u8>)> {
        self.launcher.as_ref().map(|launcher| {
            (
                launcher.class.clone(),
                launcher.class_file(ir, facade, env, opts),
            )
        })
    }

    /// Emit the accumulated facade overloads before the first lifted function, then the bridge
    /// before the first function without a source position.
    pub(super) fn before_function(
        &mut self,
        ir: &IrFile,
        function: u32,
        facade: &str,
        cw: &mut ClassWriter,
        preceding: impl FnOnce(&mut ClassWriter),
    ) {
        if ir.lifted_functions.contains_key(&function) {
            preceding(cw);
            if !ir.facts(function).source_order.is_some() {
                self.finish(ir, facade, cw, |_| {});
            }
        } else if !ir.facts(function).source_order.is_some() {
            self.finish(ir, facade, cw, preceding);
        }
    }

    /// Emit the bridge, after `preceding`, if it has not been emitted yet.
    pub(super) fn finish(
        &mut self,
        ir: &IrFile,
        facade: &str,
        cw: &mut ClassWriter,
        preceding: impl FnOnce(&mut ClassWriter),
    ) {
        if let Some(bridge) = self.bridge.take() {
            preceding(cw);
            bridge.emit(ir, facade, cw);
            if let MainBridge::Suspend(launcher) = bridge {
                self.launcher = Some(launcher);
            }
        }
    }
}

/// The entry point that gets a launcher bridge on this facade.
enum MainBridge {
    /// A parameterless `fun main()`, which the bridge calls.
    Direct(u32),
    /// A `suspend fun main`, which the bridge starts in a coroutine.
    Suspend(SuspendMain),
}

impl MainBridge {
    /// The bridge the facade needs, given the functions it emits.
    fn plan(
        ir: &IrFile,
        env: &EmitEnv,
        facade: &str,
        facade_functions: &[u32],
    ) -> Option<MainBridge> {
        let suspend = SuspendMain::of(ir, facade);
        let entry = match &suspend {
            Some(launcher) => launcher.entry,
            None => {
                let entry = ir
                    .entry_point
                    .filter(|entry| entry.parameters == MainEntryParameters::None)?
                    .function;
                if !ir.functions[entry as usize].params.is_empty() {
                    return None;
                }
                entry
            }
        };
        if !facade_functions.contains(&entry) {
            return None;
        }
        let declares_launcher = facade_functions.iter().any(|&function| {
            ir.functions[function as usize].name == LAUNCHER_NAME
                && method_descriptor(
                    &jvm_function_params(ir, function),
                    jvm_declared_ty(&env.override_results.physical_result(ir, function)),
                ) == LAUNCHER_DESCRIPTOR
        });
        (!declares_launcher).then_some(match suspend {
            Some(launcher) => MainBridge::Suspend(launcher),
            None => MainBridge::Direct(entry),
        })
    }

    fn emit(&self, ir: &IrFile, facade: &str, cw: &mut ClassWriter) {
        // kotlinc visits the bridge's header before its body's call to `main()`.
        cw.reserve_method_pool(LAUNCHER_NAME, LAUNCHER_DESCRIPTOR, None, &[]);
        let mut bridge = CodeBuilder::new(1);
        match self {
            MainBridge::Direct(entry) => {
                let entry = &ir.functions[*entry as usize].name;
                let target = cw.methodref(facade, entry, "()V");
                bridge.invokestatic(target, 0, 0);
                bridge.ret_void();
            }
            MainBridge::Suspend(launcher) => launcher.launch(cw, &mut bridge),
        }
        bridge.ensure_locals(1);
        bridge.link();
        cw.add_method(
            0x1009, // PUBLIC | STATIC | SYNTHETIC
            LAUNCHER_NAME,
            LAUNCHER_DESCRIPTOR,
            &bridge,
        );
        cw.set_method_debug(
            LAUNCHER_NAME,
            LAUNCHER_DESCRIPTOR,
            None,
            &[("args".to_string(), "[Ljava/lang/String;".to_string(), 0)],
        );
    }
}

const CONTINUATION: &str = "Lkotlin/coroutines/Continuation;";
const OBJECT_DESCRIPTOR: &str = "Ljava/lang/Object;";
const ARGUMENTS: &str = "args";
const ARGUMENTS_DESCRIPTOR: &str = "[Ljava/lang/String;";
const FUNCTION: &str = "kotlin/jvm/functions/Function1";
const LAMBDA: &str = "kotlin/jvm/internal/Lambda";
const NOT_NULL: &str = "Lorg/jetbrains/annotations/NotNull;";
const NULLABLE: &str = "Lorg/jetbrains/annotations/Nullable;";

/// The launcher a file's `suspend fun main` needs.
pub(crate) struct SuspendMain {
    pub(crate) entry: krusty::ir::FunId,
    takes_arguments: bool,
    /// The generated class's internal name.
    pub(crate) class: String,
}

impl SuspendMain {
    pub(crate) fn of(ir: &IrFile, facade: &str) -> Option<Self> {
        let entry = ir
            .entry_point
            .filter(|entry| ir.suspend_funs.contains(&entry.function))?;
        let function = &ir.functions[entry.function as usize];
        let name = &function.name;
        // Every top-level `suspend` declaration of the name holds an ordinal for its continuation
        // class, whether or not one is written: the entry point, its overloads and the extensions.
        let source_name = crate::local_class_names::continuation_source_name(ir, entry.function);
        let continuation = ir
            .suspend_funs
            .iter()
            .copied()
            .filter(|&other| {
                other == entry.function
                    || (ir.facts(other).source_order.is_some()
                        && !ir.lifted_functions.contains_key(&other)
                        && !ir.lambda_origins.contains_key(&other)
                        && !ir.foreign_inline_templates.contains(&other)
                        && !ir
                            .classes
                            .iter()
                            .any(|class| class.methods.contains(&other))
                        && crate::local_class_names::continuation_source_name(ir, other)
                            == source_name)
            })
            .map(|function| crate::local_class_names::continuation_ordinal(ir, function) as u32)
            .max()
            .expect("the entry point is one of the suspend functions");
        let taken = ir
            .lambda_origins
            .values()
            .filter_map(|origin| origin.class_provenance.as_ref())
            .chain(ir.local_class_name_provenance.values())
            .chain(ir.callable_reference_provenance.values())
            .filter(|provenance| {
                !matches!(provenance.lexical_owner, Some(IrLocalClassOwner::Class(_)))
                    && provenance.segments.len() == 1
                    && provenance.segments[0] == *name
            })
            .filter_map(|provenance| provenance.ordinal)
            .max()
            .unwrap_or(0);
        Some(SuspendMain {
            entry: entry.function,
            takes_arguments: entry.parameters == MainEntryParameters::Arguments,
            class: format!("{facade}${name}${}", continuation.max(taken) + 1),
        })
    }

    fn constructor_descriptor(&self) -> String {
        match self.takes_arguments {
            true => format!("({ARGUMENTS_DESCRIPTOR})V"),
            false => "()V".to_string(),
        }
    }

    /// The body of the facade's `main(String[])`.
    pub(super) fn launch(&self, cw: &mut ClassWriter, code: &mut CodeBuilder) {
        let class = &self.class;
        if self.takes_arguments {
            let classifier = cw.class_ref(class);
            code.new_obj(classifier);
            code.dup();
            code.aload(0);
            let constructor = cw.methodref(class, "<init>", &self.constructor_descriptor());
            code.invokespecial(constructor, 1, 0);
        } else {
            let instance = cw.fieldref(class, "INSTANCE", &format!("L{class};"));
            code.getstatic(instance, 1);
        }
        let function = cw.class_ref(FUNCTION);
        code.checkcast(function);
        let run = cw.methodref(
            "kotlin/coroutines/jvm/internal/RunSuspendKt",
            "runSuspend",
            "(Lkotlin/jvm/functions/Function1;)V",
        );
        code.invokestatic(run, 1, 0);
        code.ret_void();
    }

    /// The generated class.
    pub(super) fn class_file(
        &self,
        ir: &IrFile,
        facade: &str,
        env: &EmitEnv,
        opts: &EmitOptions,
    ) -> Vec<u8> {
        let class = self.class.as_str();
        let signature = format!("L{LAMBDA};L{FUNCTION}<{OBJECT_DESCRIPTOR}>;");
        let mut cw = new_registered_writer_generic(env, class, Some(&signature), LAMBDA, opts);
        cw.set_signature(&signature);
        cw.set_access(0x0010 | 0x0020 | 0x1000); // FINAL | SUPER | SYNTHETIC
        cw.add_interface(FUNCTION);
        let launcher = (LAUNCHER_NAME, LAUNCHER_DESCRIPTOR);
        super::enclosure::write_enclosure(
            &mut cw,
            facade,
            Some(&(launcher.0.to_string(), launcher.1.to_string())),
        );
        self.emit_invoke(ir, facade, env, &mut cw);
        self.emit_constructor(env, opts, &mut cw);
        emit_erased_invoke(env, class, &mut cw);
        if self.takes_arguments {
            cw.add_field_late_sig(
                0x0002 | 0x1000, // PRIVATE | SYNTHETIC
                ARGUMENTS,
                ARGUMENTS_DESCRIPTOR,
                None,
                None,
                None,
            );
        } else {
            singleton_instance::emit_singleton_instance_clinit(env.run, &mut cw, class);
            add_singleton_instance_field(&mut cw, class);
        }
        // kotlinc records the launcher with protected visibility, unlike a lambda of source code.
        let xi =
            super::metadata_policy::synthetic_class_xi(super::metadata_policy::SYNTHETIC_PROTECTED);
        cw.set_kotlin_metadata(3, env.metadata_stamp, xi, &[], &[]);
        env.run.finish_class(cw)
    }

    /// `invoke(completion)`: call `main` with the completion, pass its suspension on, and answer
    /// `Unit` otherwise.
    fn emit_invoke(&self, ir: &IrFile, facade: &str, env: &EmitEnv, cw: &mut ClassWriter) {
        let class = self.class.as_str();
        let descriptor = format!("({CONTINUATION}){OBJECT_DESCRIPTOR}");
        let signature = format!(
            "(L{}<{OBJECT_DESCRIPTOR}>;){OBJECT_DESCRIPTOR}",
            &CONTINUATION[1..CONTINUATION.len() - 1]
        );
        // kotlinc visits the method's header, annotations included, before its code.
        cw.reserve_method_pool(
            "invoke",
            &descriptor,
            Some(&signature),
            &[NULLABLE, NOT_NULL],
        );
        let mut code = CodeBuilder::new(2);
        if self.takes_arguments {
            code.aload(0);
            let arguments = cw.fieldref(class, ARGUMENTS, ARGUMENTS_DESCRIPTOR);
            code.getfield(arguments, 1);
        }
        if ir.wraps_tail_call_continuations {
            wrap_completion(&class.replace('/', "."), cw, &mut code);
        } else {
            code.aload(1);
        }
        let function = &ir.functions[self.entry as usize];
        let target_descriptor = method_descriptor(
            &jvm_function_params(ir, self.entry),
            jvm_declared_ty(&env.override_results.physical_result(ir, self.entry)),
        );
        let target_name = match ir.method_visibility(self.entry).is_private() {
            true => format!("access${}", function.name),
            false => function.name.clone(),
        };
        let target = cw.methodref(facade, &target_name, &target_descriptor);
        code.invokestatic(target, 1 + i32::from(self.takes_arguments), 1);
        code.dup();
        let suspended = cw.methodref(
            "kotlin/coroutines/intrinsics/IntrinsicsKt",
            "getCOROUTINE_SUSPENDED",
            "()Ljava/lang/Object;",
        );
        code.invokestatic(suspended, 0, 1);
        let resumed = code.new_label();
        code.if_acmpne(resumed);
        code.areturn();
        code.bind(resumed);
        code.pop();
        let unit = cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
        code.getstatic(unit, 1);
        code.areturn();
        let locals = [
            ("this".to_string(), format!("L{class};"), 0u16),
            ("$completion".to_string(), CONTINUATION.to_string(), 1),
        ];
        cw.reserve_method_lvt(&locals);
        env.run.finish_code_sig::<0x0011>(
            cw,
            "invoke",
            &descriptor,
            &mut code,
            2,
            Some(&signature),
        );
        cw.set_method_debug("invoke", &descriptor, None, &locals);
        cw.set_method_nullability("invoke", &descriptor, Some(NULLABLE), &[Some(NOT_NULL)]);
    }

    fn emit_constructor(&self, env: &EmitEnv, opts: &EmitOptions, cw: &mut ClassWriter) {
        let class = self.class.as_str();
        let descriptor = self.constructor_descriptor();
        let annotations: &[&str] = match self.takes_arguments {
            true => &[NOT_NULL],
            false => &[],
        };
        cw.reserve_method_pool("<init>", &descriptor, None, annotations);
        let words = 1 + u16::from(self.takes_arguments);
        let mut code = CodeBuilder::new(words);
        if self.takes_arguments && opts.param_assertions {
            code.aload(1);
            code.push_string(ARGUMENTS, cw);
            let check = cw.methodref(
                "kotlin/jvm/internal/Intrinsics",
                "checkNotNullParameter",
                "(Ljava/lang/Object;Ljava/lang/String;)V",
            );
            code.invokestatic(check, 2, 0);
        }
        code.aload(0);
        code.push_int(1, cw);
        let base = cw.methodref(LAMBDA, "<init>", "(I)V");
        code.invokespecial(base, 1, 0);
        let mut locals = vec![("this".to_string(), format!("L{class};"), 0u16)];
        if self.takes_arguments {
            code.aload(0);
            code.aload(1);
            let arguments = cw.fieldref(class, ARGUMENTS, ARGUMENTS_DESCRIPTOR);
            code.putfield(arguments, 2);
            locals.push((ARGUMENTS.to_string(), ARGUMENTS_DESCRIPTOR.to_string(), 1));
        }
        code.ret_void();
        cw.reserve_method_lvt(&locals);
        env.run
            .finish_code::<0x0000>(cw, "<init>", &descriptor, &mut code, words);
        cw.set_method_debug("<init>", &descriptor, None, &locals);
        if self.takes_arguments {
            cw.set_method_nullability("<init>", &descriptor, None, &[Some(NOT_NULL)]);
        }
    }
}

/// `invoke(Object)`, the `Function1` method, which casts and calls the typed `invoke`.
fn emit_erased_invoke(env: &EmitEnv, class: &str, cw: &mut ClassWriter) {
    let erased = format!("({OBJECT_DESCRIPTOR}){OBJECT_DESCRIPTOR}");
    cw.seed_utf8("invoke");
    cw.seed_utf8(&erased);
    let mut code = CodeBuilder::new(2);
    code.aload(0);
    code.aload(1);
    let continuation = cw.class_ref("kotlin/coroutines/Continuation");
    code.checkcast(continuation);
    let typed = cw.methodref(
        class,
        "invoke",
        &format!("({CONTINUATION}){OBJECT_DESCRIPTOR}"),
    );
    code.invokevirtual(typed, 1, 1);
    code.areturn();
    let locals = [
        ("this".to_string(), format!("L{class};"), 0u16),
        ("$completion".to_string(), OBJECT_DESCRIPTOR.to_string(), 1),
    ];
    cw.reserve_method_lvt(&locals);
    env.run
        .finish_code::<0x1041>(cw, "invoke", &erased, &mut code, 2);
    cw.set_method_debug("invoke", &erased, None, &locals);
}

/// From Kotlin 2.5 the tail call hands `main` its completion wrapped in the launcher's own
/// async stack trace entry, which lists `this`.
fn wrap_completion(owner: &str, cw: &mut ClassWriter, code: &mut CodeBuilder) {
    code.push_string(owner, cw);
    code.push_string("invoke", cw);
    let source = cw.source_file_name().unwrap_or_default();
    code.push_string(&source, cw);
    code.push_int(0, cw);
    code.push_int(2, cw);
    let object = cw.class_ref("java/lang/Object");
    code.anewarray(object);
    code.dup();
    code.push_int(0, cw);
    code.push_string("this", cw);
    code.array_store(0x53, 1);
    code.dup();
    code.push_int(1, cw);
    code.aload(0);
    code.array_store(0x53, 1);
    code.aload(1);
    let wrap = cw.methodref(
        "kotlin/coroutines/jvm/internal/TailCallAsyncStackTraceEntryKt",
        "wrapContinuation",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I[Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Lkotlin/coroutines/Continuation;",
    );
    code.invokestatic(wrap, 6, 1);
}
