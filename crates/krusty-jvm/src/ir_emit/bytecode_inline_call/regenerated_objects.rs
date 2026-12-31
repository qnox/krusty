//! The anonymous objects of an inlined classpath body, regenerated as classes of the caller's:
//! the call-site half of kotlinc's `AnonymousObjectTransformer`, which names each copy after the
//! calling function and the callee (`ClassCodegen.getRegeneratedObjectNameGenerator`) and points
//! its `EnclosingMethod` at the calling method.

use krusty::fx_hash::HashMap;
use std::rc::Rc;

use super::*;
use crate::ir_emit::signature_formatter::Wildcards;
use crate::ir_emit::JvmSignatureFormatter;
use krusty::backend::BackendClassifierSource;
use krusty::jvm::bytecode_passes::redundant_boxing::ValueClassDescriptors;
use krusty::jvm::class_node::ClassNode;
use krusty::jvm::inline::RegeneratedClass;
use krusty::jvm::inliner::{
    copy_sam_wrapper, copy_when_mapping, regenerate, AnonymousObjects, CallSite, CallSiteSource,
    ClassNameGenerators, InlineError, ObjectLambda, RegeneratedObject, Regeneration,
    RegenerationError,
};
use krusty::jvm::reified_arguments::ReifiedArguments;
use krusty::jvm::source_map::SourceMap;

/// The ABI name of a SAM wrapper copied into `owner`, when `class` is declared to have that role.
/// The class's declaration selects the operation; its spelling is consumed only to format the
/// copied JVM class name.
fn sam_wrapper_copy_name(
    bodies: &dyn MethodBodies,
    generators: &mut ClassNameGenerators,
    owner: &str,
    class: &str,
) -> Result<Option<(String, bool)>, RegenerationError> {
    if bodies.regenerated_class(class) != Some(RegeneratedClass::SamWrapper) {
        return Ok(None);
    }
    generators
        .sam_wrapper(owner, class)
        .map(Some)
        .ok_or(RegenerationError::Unsupported(
            "a SAM wrapper without its ABI name segment",
        ))
}

/// The method whose inline calls regenerate objects: its JVM identity, the name of the Kotlin
/// function it realizes, which names the copies, and the classifiers its type arguments' signatures
/// are written from.
#[derive(Clone)]
pub(in crate::ir_emit) struct RegenerationSite<'a> {
    pub method: String,
    pub descriptor: String,
    /// The Kotlin function name the copies are numbered under. Empty when `special` is set.
    pub function: String,
    /// A constructor or another JVM special method: copies are numbered under `$special`.
    pub special: bool,
    /// The method is a non-private inline function, whose copies are public ABI too
    /// (`isInPublicInlineScope`).
    pub public_inline: bool,
    /// The class the copies are named after and enclosed by when it is not the emitting class: a
    /// lambda realized as a class of its own whose body the emitting class implements.
    pub owner: Option<String>,
    /// The lambda whose spliced body each expression of this function lies in. kotlinc numbers a
    /// copy an inline call inside such a body makes under the lambda's name
    /// (`box$lambda$0$$inlined$…`), though the copy stays enclosed by this method.
    pub spliced_lambdas: Rc<HashMap<u32, String>>,
    pub symbols: &'a dyn BackendClassifierSource,
}

/// The name of the lambda each expression of `function` lies in the spliced body of, innermost
/// first. A spliced lambda's body is the block its frame marker opens.
fn spliced_lambda_scopes(ir: &IrFile, function: u32) -> Rc<HashMap<u32, String>> {
    let mut scopes = HashMap::default();
    let Some(body) = ir.functions.get(function as usize).and_then(|f| f.body) else {
        return Rc::default();
    };
    let mut pending = vec![(body, None::<u32>)];
    while let Some((expression, lambda)) = pending.pop() {
        if let Some(lambda) = lambda {
            scopes.insert(expression, ir.functions[lambda as usize].name.clone());
        }
        // The operands a splice binds precede its frame marker and are written outside the
        // lambda; only what follows the marker is the lambda's body.
        if let IrExpr::Block { stmts, value } = ir.expr(expression) {
            let marker = stmts.iter().position(|&statement| {
                matches!(
                    ir.debug_local_provenance(statement),
                    Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
                )
            });
            if let Some(marker) = marker {
                let Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker {
                    implementation,
                    ..
                }) = ir.debug_local_provenance(stmts[marker])
                else {
                    unreachable!("the marker was just found")
                };
                for (position, &statement) in stmts.iter().enumerate() {
                    let owner = if position > marker {
                        Some(implementation)
                    } else {
                        lambda
                    };
                    pending.push((statement, owner));
                }
                if let Some(value) = value {
                    pending.push((*value, Some(implementation)));
                }
                continue;
            }
        }
        // A lambda literal an inline call takes in bytecode keeps its body here: the call emits
        // that body in place, and kotlinc numbers the copies it makes under the lambda's name.
        if let IrExpr::Lambda {
            impl_fn,
            captures,
            inline_body,
            ..
        } = ir.expr(expression)
        {
            pending.extend(captures.iter().map(|&capture| (capture, lambda)));
            pending.extend(inline_body.iter().map(|&body| (body, Some(*impl_fn))));
            continue;
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| {
            pending.push((child, lambda));
        });
    }
    if scopes.is_empty() {
        Rc::default()
    } else {
        Rc::new(scopes)
    }
}

/// Whether `function` is a property's getter or setter.
fn is_property_accessor(ir: &IrFile, function: u32) -> bool {
    ir.local_property_layouts
        .values()
        .any(|layout| match layout {
            krusty::ir::IrLocalPropertyLayout::TopLevelStorage { getter, setter, .. }
            | krusty::ir::IrLocalPropertyLayout::Member { getter, setter, .. } => {
                *getter == Some(function) || *setter == Some(function)
            }
            krusty::ir::IrLocalPropertyLayout::TopLevelAccessor { getter, setter, .. }
            | krusty::ir::IrLocalPropertyLayout::MemberExtension { getter, setter, .. } => {
                *getter == function || *setter == Some(function)
            }
        })
}

/// The JVM descriptor of the method a lambda realized as a class of its own implements: its SAM
/// method's erased descriptor, or `invoke`'s over `Object`s.
fn class_realized_method_descriptor(ir: &IrFile, function: u32) -> Option<String> {
    ir.exprs.iter().find_map(|expression| match expression {
        IrExpr::Lambda {
            impl_fn,
            arity,
            captures,
            sam,
            ..
        } if *impl_fn == function => match sam {
            Some(target) => super::super::lambda_class::sam_bootstrap_descriptors(
                ir,
                function,
                target,
                captures.len(),
            )
            .ok()
            .map(|descriptors| descriptors.erased_method),
            None => Some(format!(
                "({})Ljava/lang/Object;",
                "Ljava/lang/Object;".repeat(*arity as usize)
            )),
        },
        _ => None,
    })
}

impl<'a> RegenerationSite<'a> {
    /// The site of the function `function`, emitted as its own method under `descriptor`: a
    /// declared function, a suspend lambda's `invokeSuspend`, a lambda class's `invoke`, or a
    /// lambda's implementation method.
    /// kotlinc numbers each copy under the emitted method's name and points its `EnclosingMethod`
    /// at that method, except from a lambda's method, where it names the function the lambda is
    /// written in. An inline function's copies are its own, as kotlinc's are, and public ABI
    /// when the function is not private. This stage regenerates objects nowhere else: not in a
    /// `$DefaultImpls` copy (`own_method` false) or an accessor, whose copies kotlinc names or
    /// writes differently. A constructor is [`Self::constructor`].
    pub(in crate::ir_emit) fn of_function(
        ir: &IrFile,
        function: u32,
        own_method: bool,
        descriptor: &str,
        env: &EmitEnv<'a>,
    ) -> Option<RegenerationSite<'a>> {
        if !own_method {
            return None;
        }
        let declaration = &ir.functions[function as usize];
        let name = &declaration.name;
        // Another file's inline function, compiled here for its callers, is declared there. A
        // declared function's JVM name may differ from its Kotlin name (an `internal` member's
        // module suffix, a value-class mangling, `@JvmName`), so its declaration, not the
        // spelling of its name, says it is one. A lambda's body is written in a function but is
        // not that function.
        let declared = (ir.function_position(function).decl_line.is_some()
            && ir.facts(function).source_name.is_some()
            && !ir.lambda_origins.contains_key(&function)
            && !ir.local_function_spans.contains_key(&function))
            || ir.foreign_inline_templates.contains(&function);
        let suspend_lambda_body = declaration
            .dispatch_receiver
            .and_then(|class| env.emit_time_machines.suspend_lambda(class))
            .is_some_and(|lambda| lambda.invoke_suspend == function);
        // A `-Xlambdas=class` lambda's body is its class's `invoke`, a method of its own.
        let class_lambda_body = declaration
            .dispatch_receiver
            .and_then(|class| ir.class_id_by_name(class))
            .and_then(|class| ir.classes.get(class as usize)?.lambda.as_ref())
            .is_some_and(|lambda| lambda.invoke == function);
        let facade = env.facade_class.render();
        let mut owner = None;
        if is_property_accessor(ir, function) {
            // An accessor's name is special: kotlinc numbers its copies under `$special`.
            return Some(Self::special(name, descriptor, env.signature_symbols));
        }
        let (method, descriptor) = if declared || suspend_lambda_body || class_lambda_body {
            (name.clone(), descriptor.to_string())
        } else if ir.local_function_spans.contains_key(&function) {
            // A local function is its lifted method.
            (name.clone(), descriptor.to_string())
        } else if let Some((class, method)) =
            super::super::lambda_class_names::class_realized_function_location(
                ir,
                function,
                &facade,
                super::super::LambdaClassLookup::Finalized(env.class_lambda_methods),
            )
        {
            // A lambda realized as a class of its own: kotlinc writes the body in that class's
            // method, which encloses and names the copies.
            let descriptor = class_realized_method_descriptor(ir, function)?;
            owner = Some(class);
            (method, descriptor)
        } else if ir.lambda_origins.contains_key(&function) {
            let (_, method) = super::super::enclosure::lambda_body_enclosure(
                ir,
                env.override_results,
                function,
                &facade,
            )?;
            // A lambda with no enclosing method is written in a static initializer: a top-level,
            // object, or companion property. kotlinc encloses its copies in `<clinit>`.
            method.unwrap_or_else(|| ("<clinit>".to_string(), "()V".to_string()))
        } else {
            return None;
        };
        // Copies of a class-realized lambda's body are named after the method it implements.
        // A declared function's copies are named after its Kotlin name, not the module-suffixed
        // JVM name its method carries (`P$merged$$inlined$sortedBy$1` in `merged$main`).
        let numbered_under = if owner.is_some() {
            method.clone()
        } else if declared && !suspend_lambda_body && !class_lambda_body {
            ir.facts(function)
                .source_name
                .as_ref()
                .unwrap_or(name)
                .clone()
        } else {
            name.clone()
        };
        // A copy is public ABI when the code it is written in is (`isInPublicInlineScope`): a
        // non-private inline function, a class declared in one, or a lambda class that function's
        // ABI publishes.
        let public_inline = super::super::metadata_policy::in_public_inline_scope(
            ir,
            Some(krusty::ir::IrEnclosure::Function(function)),
        ) || ir.classes.iter().any(|class| {
            class
                .lambda
                .as_ref()
                .is_some_and(|lambda| lambda.invoke == function && lambda.public_inline_abi)
        });
        Some(RegenerationSite {
            method,
            descriptor,
            function: numbered_under,
            special: false,
            public_inline,
            owner,
            spliced_lambdas: spliced_lambda_scopes(ir, function),
            symbols: env.signature_symbols,
        })
    }

    /// The site of `function`'s `$default` stub `method`. kotlinc numbers the copies its default
    /// expressions' inline calls make under the stub's own name and encloses them in the stub. A
    /// constructor's stub is a constructor: [`Self::constructor`].
    pub(in crate::ir_emit) fn default_stub(
        ir: &IrFile,
        function: u32,
        method: &str,
        descriptor: &str,
        symbols: &'a dyn BackendClassifierSource,
    ) -> RegenerationSite<'a> {
        RegenerationSite {
            method: method.to_string(),
            descriptor: descriptor.to_string(),
            function: method.to_string(),
            special: false,
            public_inline: ir.inline_fns.contains(&function)
                && !ir.method_visibility(function).is_private(),
            owner: None,
            spliced_lambdas: Rc::default(),
            symbols,
        }
    }

    /// The site of a constructor. kotlinc numbers its regenerated objects under `$special` and
    /// points `EnclosingMethod` at `<init>` with `descriptor`. `public_inline` is whether the
    /// class is declared in a public inline function's scope, which its constructor code shares.
    pub(in crate::ir_emit) fn constructor(
        descriptor: &str,
        public_inline: bool,
        symbols: &'a dyn BackendClassifierSource,
    ) -> RegenerationSite<'a> {
        RegenerationSite {
            public_inline,
            ..Self::special("<init>", descriptor, symbols)
        }
    }

    /// The site of a JVM special method. Copies are numbered under `$special` and retain this
    /// method as their `EnclosingMethod`; unlike a source function, no Kotlin name participates in
    /// the generated class name.
    pub(in crate::ir_emit) fn special(
        method: &str,
        descriptor: &str,
        symbols: &'a dyn BackendClassifierSource,
    ) -> RegenerationSite<'a> {
        RegenerationSite {
            method: method.to_string(),
            descriptor: descriptor.to_string(),
            function: String::new(),
            special: true,
            public_inline: false,
            owner: None,
            spliced_lambdas: Rc::default(),
            symbols,
        }
    }

    pub(in crate::ir_emit) fn class_initializer(
        symbols: &'a dyn BackendClassifierSource,
    ) -> RegenerationSite<'a> {
        Self::special("<clinit>", "()V", symbols)
    }
}

/// What one emit run has handed out for regenerated objects: the per-class name generators, and
/// the object each inline call already regenerated, which the `$$forInline` copy of the same
/// method reuses instead of regenerating again under another name.
#[derive(Clone, Default)]
pub(in crate::ir_emit) struct RegeneratedNames {
    generators: HashMap<String, ClassNameGenerators>,
    calls: HashMap<RegeneratedCall, RegeneratedObject>,
}

/// One object of one inline call, in the function the calling class numbers it under.
#[derive(Clone, Eq, Hash, PartialEq)]
struct RegeneratedCall {
    owner: String,
    function: Option<String>,
    call_expression: u32,
    class: String,
    constructor_desc: String,
    /// Which of the body's constructions of `class` this is, counted from zero. kotlinc gives each
    /// its own copy, while a second compilation of the same call takes the same copies again.
    construction: usize,
}

/// The names of one emit run's regenerated objects.
#[derive(Default)]
pub(in crate::ir_emit) struct RegeneratedObjectNames(std::cell::RefCell<RegeneratedNames>);

impl RegeneratedObjectNames {
    /// Forget every name handed out: a discarded emit pass must not number the next one's copies.
    pub(in crate::ir_emit) fn clear(&self) {
        *self.0.borrow_mut() = RegeneratedNames::default();
    }

    /// The names handed out so far, to hand out again after a compilation that is not written.
    pub(super) fn snapshot(&self) -> RegeneratedNames {
        self.0.borrow().clone()
    }

    pub(super) fn restore(&self, names: RegeneratedNames) {
        *self.0.borrow_mut() = names;
    }
}

/// The objects of one call to `callee`: each copy is named and kept as the inlining writes it.
pub(super) struct CallObjects<'a> {
    ir: &'a IrFile,
    bodies: &'a dyn MethodBodies,
    run: &'a EmitRun,
    owner: String,
    site: Option<RegenerationSite<'a>>,
    call_expression: u32,
    version: krusty::jvm::classfile::ClassFileVersion,
    /// The `@Metadata` stamp the caller writes: the inlining module's `mv` and pre-release flag, as
    /// kotlinc's `AnonymousObjectTransformer` rewrites the copied class's annotation with them.
    metadata_stamp: krusty::jvm::classfile::MetadataStamp,
    callee: String,
    /// The caller's source map as the call's lambdas left it: their lines are lines of it.
    caller_lines: SourceMap,
    value_classes: Rc<ValueClassDescriptors>,
    optimizer_quirks: krusty::kotlin_version::ReferenceProfile,
    reified: ReifiedArguments,
    /// The calling class's source file name.
    source_file: Option<String>,
    /// The call's line, zero-based as kotlinc's IR reports it to a copy's state machine.
    call_line: Option<u16>,
    /// The callee is a same-module function inlined from the body this pass compiled for it.
    same_module: bool,
    /// How many times this inlining of the body has constructed each class so far.
    constructions: HashMap<String, usize>,
}

impl<'a> Emitter<'a> {
    /// The objects of the call `call_expression` to `callee`, whose lambdas' lines are lines of
    /// `caller_lines`.
    pub(super) fn call_objects(
        &self,
        call_expression: u32,
        callee: &str,
        caller_lines: SourceMap,
    ) -> CallObjects<'a> {
        let reified = crate::reified_operations::splice_arguments(
            self.ir,
            call_expression,
            &self.facade,
            self.ir.recursive_type_of,
            &|ty| self.rendered_inlined_cast_target(ty),
        );
        CallObjects {
            ir: self.ir,
            bodies: self.bodies,
            run: self.run,
            owner: self.owner.clone(),
            site: self.regeneration_site.clone(),
            call_expression,
            version: self.cw.version(),
            metadata_stamp: self.metadata_stamp,
            callee: callee.to_string(),
            caller_lines,
            value_classes: self.cw.value_classes(),
            optimizer_quirks: self.cw.optimizer_quirks(),
            reified,
            constructions: HashMap::default(),
            same_module: self.ir.compiled_inline_call(call_expression).is_some(),
            source_file: self.cw.source_file_name(),
            call_line: self
                .ir
                .source_line(call_expression)
                .and_then(|line| u16::try_from(line.checked_sub(1)?).ok()),
        }
    }
}

impl CallObjects<'_> {
    /// Each of the callee's type parameters with its argument at this call, as the signature
    /// kotlinc's `TypeParameterMappings` writes for it (`mapTypeParameter`, in its
    /// `GENERIC_ARGUMENT` mode: `List<String>` signs `List<+String>`, the declaration-site wildcard
    /// a parameter position would drop over a final class kept).
    fn type_arguments(&self, site: &RegenerationSite<'_>) -> Option<Vec<(String, String)>> {
        let formatter = JvmSignatureFormatter::with_symbols(self.ir, site.symbols, self.run);
        let Some(arguments) = self
            .ir
            .inline_call_type_arguments
            .get(&self.call_expression)
        else {
            return Some(Vec::new());
        };
        arguments
            .iter()
            .map(|(name, ty)| Some((name.clone(), formatter.ty_at(ty, Wildcards::Generic)?)))
            .collect()
    }
}

impl AnonymousObjects for CallObjects<'_> {
    fn same_module(&self) -> bool {
        self.same_module
    }

    fn regenerate(
        &mut self,
        class: &str,
        constructor_desc: &str,
        lambdas: &[ObjectLambda<'_>],
        suspend_values: &[usize],
        prior_classes: &[(String, String)],
    ) -> Result<RegeneratedObject, InlineError> {
        let unsupported =
            |reason| InlineError::Regeneration(RegenerationError::Unsupported(reason));
        let site = self
            .site
            .as_ref()
            .ok_or(unsupported("an object inlined outside a named function"))?;
        // The class the copies are named after: the emitting class, or the class a lambda body it
        // implements is realized as.
        let owner = site.owner.clone().unwrap_or_else(|| self.owner.clone());
        let type_arguments = self
            .type_arguments(site)
            .ok_or(unsupported("a type argument without a generic signature"))?;
        let enum_entries = super::super::entries_mappings::CallEnumEntries {
            classifiers: site.symbols,
            run: self.run,
            owner: &self.owner,
        };
        let bytes = self.bodies.class_file(class).ok_or(unsupported(
            "an object whose class file is not on the classpath",
        ))?;
        let original = ClassNode::read(&bytes)
            .map_err(|_| unsupported("an object class that does not read"))?;
        let mut state = self.run.regenerated_object_names.0.borrow_mut();
        let state = &mut *state;
        let generators = state.generators.entry(owner.clone()).or_default();
        // A SAM wrapper is copied, not regenerated: kotlinc replays it under the calling class's
        // name once and shares the copy among that class's inline calls.
        let wrapper = sam_wrapper_copy_name(self.bodies, generators, &owner, class)
            .map_err(InlineError::Regeneration)?;
        if let Some((new_class, first)) = wrapper {
            let bytes = copy_sam_wrapper(&original, &new_class, self.version)
                .map_err(InlineError::Regeneration)?;
            if first {
                self.run
                    .machine_classes
                    .borrow_mut()
                    .push((new_class.clone(), bytes));
            }
            return Ok(RegeneratedObject {
                name: new_class,
                constructor_desc: constructor_desc.to_string(),
                lambda_order: (0..lambdas.len()).collect(),
                reified_parameters_remain: false,
            });
        }
        let kotlin_name = (!site.special).then(|| {
            site.spliced_lambdas
                .get(&self.call_expression)
                .map_or(site.function.as_str(), String::as_str)
        });
        let constructed = self.constructions.entry(class.to_owned()).or_default();
        let construction = *constructed;
        *constructed += 1;
        let call = RegeneratedCall {
            owner: owner.clone(),
            function: kotlin_name.map(str::to_owned),
            call_expression: self.call_expression,
            class: class.to_owned(),
            constructor_desc: constructor_desc.to_owned(),
            construction,
        };
        if let Some(regenerated) = state.calls.get(&call) {
            return Ok(regenerated.clone());
        }
        let object_names = generators
            .for_function(&owner, kotlin_name)
            .for_inlined_method(&self.callee)
            .next_object();
        let new_class = object_names.class().to_string();
        let regenerated = regenerate(
            &Regeneration {
                original: &original,
                new_class: &new_class,
                constructor_desc,
                call_site: CallSite {
                    owner: &owner,
                    method: &site.method,
                    descriptor: &site.descriptor,
                    public_inline_scope: site.public_inline,
                    source: CallSiteSource {
                        file: self.source_file.as_deref().unwrap_or_default(),
                        line: self.call_line,
                        policy: crate::ir_emit::transformed_suspensions::coroutine_policy(self.ir),
                    },
                },
                calling_class: &self.owner,
                type_arguments: &type_arguments,
                prior_classes,
                version: self.version,
                metadata_stamp: self.metadata_stamp,
                lambdas,
                suspend_values,
                caller_lines: &self.caller_lines,
                classes: &self.bodies,
                value_classes: &self.value_classes,
                optimizer_quirks: self.optimizer_quirks,
                reified: &self.reified,
                enum_entries: &enum_entries,
                continuation: None,
                same_module: self.same_module,
                reference: self.ir.reference,
            },
            object_names,
        )
        .map_err(InlineError::Regeneration)?;
        let mut shared_wrappers = Vec::new();
        for wrapper in regenerated.sam_wrappers {
            let (name, first) = generators
                .sam_wrapper(&owner, &wrapper.original)
                .ok_or(unsupported("a SAM wrapper without its ABI name segment"))?;
            debug_assert_eq!(name, wrapper.name, "one name for the calling class's copy");
            if first {
                shared_wrappers.push((wrapper.name, wrapper.bytes));
            }
        }
        let mut classes = self.run.machine_classes.borrow_mut();
        classes.push((new_class.clone(), regenerated.bytes));
        classes.extend(regenerated.nested);
        classes.extend(shared_wrappers);
        let object = RegeneratedObject {
            name: new_class,
            constructor_desc: regenerated.constructor_desc,
            lambda_order: regenerated.lambda_order,
            reified_parameters_remain: regenerated.reified_parameters_remain,
        };
        state.calls.insert(call, object.clone());
        Ok(object)
    }

    fn regenerate_when_mapping(
        &mut self,
        class: &str,
        field: &str,
    ) -> Result<Option<String>, InlineError> {
        let unsupported =
            |reason| InlineError::Regeneration(RegenerationError::Unsupported(reason));
        let site = self
            .site
            .as_ref()
            .ok_or(unsupported("a table read inlined outside a named function"))?;
        let owner = site.owner.clone().unwrap_or_else(|| self.owner.clone());
        let bytes = self.bodies.class_file(class).ok_or(unsupported(
            "a `$WhenMappings` class whose class file is not on the classpath",
        ))?;
        let original = ClassNode::read(&bytes)
            .map_err(|_| unsupported("a `$WhenMappings` class that does not read"))?;
        let kotlin_name = (!site.special).then(|| {
            site.spliced_lambdas
                .get(&self.call_expression)
                .map_or(site.function.as_str(), String::as_str)
        });
        let mut names = self.run.regenerated_object_names.0.borrow_mut();
        let object = names
            .generators
            .entry(owner.clone())
            .or_default()
            .for_function(&owner, kotlin_name)
            .for_inlined_method(&self.callee)
            .next_object()
            .class()
            .to_string();
        let simple = class.rsplit('/').next().unwrap_or(class);
        let new_class = format!("{object}$wm${simple}");
        let copy = copy_when_mapping(&original, field, &new_class, self.version)
            .map_err(InlineError::Regeneration)?;
        self.run
            .machine_classes
            .borrow_mut()
            .push((new_class.clone(), copy));
        Ok(Some(new_class))
    }

    fn regenerate_singleton(
        &mut self,
        class: &str,
        prior_classes: &[(String, String)],
    ) -> Result<RegeneratedObject, InlineError> {
        let unsupported =
            |reason| InlineError::Regeneration(RegenerationError::Unsupported(reason));
        let bytes = self.bodies.class_file(class).ok_or(unsupported(
            "an object whose class file is not on the classpath",
        ))?;
        let original = ClassNode::read(&bytes)
            .map_err(|_| unsupported("an object class that does not read"))?;
        let mut constructors = original
            .methods
            .iter()
            .filter(|method| method.name == "<init>");
        let constructor = constructors
            .next()
            .ok_or(unsupported("a class without a constructor"))?;
        if constructors.next().is_some() {
            return Err(unsupported("more than one constructor"));
        }
        let descriptor = constructor.desc.clone();
        self.regenerate(class, &descriptor, &[], &[], prior_classes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::jvm::classreader::MethodCode;

    struct DeclaredRole(Option<RegeneratedClass>);

    impl MethodBodies for DeclaredRole {
        fn body(&self, _owner: &str, _name: &str, _descriptor: &str) -> Option<MethodCode> {
            None
        }

        fn regenerated_class(&self, _internal: &str) -> Option<RegeneratedClass> {
            self.0
        }
    }

    #[test]
    fn sam_copy_dispatch_uses_the_declared_role_before_formatting_its_abi_name() {
        let mut generators = ClassNameGenerators::default();
        assert_eq!(
            sam_wrapper_copy_name(
                &DeclaredRole(Some(RegeneratedClass::AnonymousObject)),
                &mut generators,
                "CallerKt",
                "LibraryKt$sam$LooksLikeAWrapper",
            ),
            Ok(None),
        );
        assert_eq!(
            sam_wrapper_copy_name(
                &DeclaredRole(Some(RegeneratedClass::SamWrapper)),
                &mut generators,
                "CallerKt",
                "LibraryKt$sam$i$java_util_function_Supplier$0",
            ),
            Ok(Some((
                "CallerKt$inlined$sam$i$java_util_function_Supplier$0".to_string(),
                true,
            ))),
        );
        assert_eq!(
            sam_wrapper_copy_name(
                &DeclaredRole(Some(RegeneratedClass::SamWrapper)),
                &mut generators,
                "CallerKt",
                "LibraryKt$missingSegment",
            ),
            Err(RegenerationError::Unsupported(
                "a SAM wrapper without its ABI name segment",
            )),
        );
    }
}
