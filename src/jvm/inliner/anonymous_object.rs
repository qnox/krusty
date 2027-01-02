//! kotlinc's `AnonymousObjectTransformer`: an anonymous object an inline function's body creates is
//! copied, for each call site the body is inlined into, as a class of the caller's
//! (`<caller>$<function>$$inlined$<callee>$<n>`).
//!
//! The copy keeps the original's declarations and bodies with every reference to the original
//! renamed, regenerates its constructor and captured fields, records the original's name in its
//! `@Metadata`, points `EnclosingMethod` at the calling method, and carries a source map that
//! still names the original's source. Its members are written in the order the transformer visits
//! them, which is what fixes the order of the copy's constant pool.
//!
//! An object whose constructor is passed one of the call's inline lambdas (a `crossinline` one)
//! inlines it: the copy keeps the lambda's captured values instead of the lambda, and each of its
//! methods that called the lambda runs the lambda's body in its place (see `lambda_inlining`).
//! Objects whose bodies create anonymous objects of their own are a later stage.

mod constructor;
use constructor::DeclaredCapture;
mod field_names;
use field_names::FieldNames;
mod lambda_inlining;
use lambda_inlining::FieldLambda;
mod nested_objects;
use nested_objects::{AlreadyRegenerated, NestedObjects};
mod sam_wrapper;
mod suspend_methods;
mod type_remapper;
mod when_mapping;

use super::lambda_expansion::CAPTURED_THIS;

/// The suffix kotlinc gives an object's own outer instance when an inlined lambda captures one too
/// (`AsmUtil.INLINE_FUN_THIS_0_SUFFIX`).
const INLINE_FUN_THIS_0_SUFFIX: &str = "$inline_fun";
use crate::fx_hash::HashMap;
use std::rc::Rc;

use crate::jvm::bytecode_passes::redundant_boxing::ValueClassDescriptors;
use crate::jvm::class_node::{Annotation, ClassMethod, ClassNode, ElementValue, FieldNode};
use crate::jvm::classfile::{ClassWriter, CopyError, InnerClassSpec};
use crate::jvm::metadata::anonymous_origin::{record_origin_name, MetadataStrings};
use crate::jvm::metadata::MetadataDecodeError;
use crate::jvm::method_node::{Insn, MethodNode, Node};
use crate::jvm::source_map::{DependencyMap, SourceMap};

use super::class_roles::ClassRoles;
use super::name_generator::NameGenerator;
use super::object_regeneration::RegeneratedObject;
use super::{InlineError, ObjectLambda};

pub(super) use lambda_inlining::keeps_passed_lambda_as_value;
pub use sam_wrapper::copy_sam_wrapper;
pub use suspend_methods::CallSiteSource;
use suspend_methods::ContinuationMachine;
pub(crate) use type_remapper::{MalformedType, TypeRemapper};
pub use when_mapping::copy_when_mapping;

const GETSTATIC: u8 = 0xb2;
const INVOKESPECIAL: u8 = 0xb7;
const NEW: u8 = 0xbb;

/// `ACC_SYNTHETIC | ACC_FINAL`, a regenerated captured field's access
/// (`NO_FLAG_PACKAGE_PRIVATE | ACC_SYNTHETIC | ACC_FINAL`).
const CAPTURED_FIELD_ACCESS: u16 = 0x1010;
/// `JvmAnnotationNames.METADATA_PUBLIC_ABI_FLAG`.
const METADATA_PUBLIC_ABI_FLAG: i32 = 1 << 7;
const METADATA_DESC: &str = "Lkotlin/Metadata;";
const DEBUG_METADATA_DESC: &str = "Lkotlin/coroutines/jvm/internal/DebugMetadata;";
const SUSPEND_LAMBDA: &str = "kotlin/coroutines/jvm/internal/SuspendLambda";
const SOURCE_DEBUG_EXTENSION_DESC: &str = "Lkotlin/jvm/internal/SourceDebugExtension;";
/// The package of the coroutine base classes (`isCoroutineSuperClass`).
const COROUTINE_BASE_PACKAGE: &str = "kotlin/coroutines/jvm/internal/";
const CONTINUATION_IMPL: &str = "kotlin/coroutines/jvm/internal/ContinuationImpl";

/// Why an anonymous object could not be regenerated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegenerationError {
    /// A shape the ported stages do not regenerate yet.
    Unsupported(&'static str),
    /// A member could not be written as it was.
    Copy(CopyError),
    /// The original's `@Metadata` could not be read.
    Metadata(MetadataDecodeError),
    /// A descriptor or signature of the original does not parse.
    Malformed(MalformedType),
    /// A lambda could not be inlined into a method of the copy.
    Inlining(Box<InlineError>),
    /// The stack a lambda was inlined over could not be saved around it.
    FixStack(crate::jvm::bytecode_passes::fix_stack::FixStackError),
    /// The coroutine transformer could not build a suspend method of the copy.
    Coroutine(crate::jvm::bytecode_passes::coroutines::CoroutineError),
}

impl From<MalformedType> for RegenerationError {
    fn from(malformed: MalformedType) -> Self {
        RegenerationError::Malformed(malformed)
    }
}

/// The method an object is regenerated for (`InlineCallSiteInfo`).
#[derive(Clone, Copy, Debug)]
pub struct CallSite<'a> {
    pub owner: &'a str,
    pub method: &'a str,
    pub descriptor: &'a str,
    /// Whether the method is a public inline function, which makes the copy public ABI too
    /// (`isInPublicInlineScope`).
    pub public_inline_scope: bool,
    /// Where the call is, which the copy's suspend methods report.
    pub source: CallSiteSource<'a>,
}

/// One object to regenerate (`AnonymousObjectTransformationInfo`).
pub struct Regeneration<'a> {
    pub original: &'a ClassNode,
    pub new_class: &'a str,
    /// The descriptor the inline body calls the original's constructor through.
    pub constructor_desc: &'a str,
    pub call_site: CallSite<'a>,
    /// The class the inline call is written in, which owns the copies of the SAM wrappers the
    /// copy's methods construct.
    pub calling_class: &'a str,
    /// The inline function's type arguments at the call, each as `(parameter name, signature)`.
    pub type_arguments: &'a [(String, String)],
    /// Anonymous classes already regenerated earlier in the same inlined body. A later copy can
    /// capture or otherwise name one of them and must point at the call-site class.
    pub prior_classes: &'a [(String, String)],
    /// The call's reified arguments, which specialize `reifiedOperationMarker` in the copy.
    pub reified: &'a crate::jvm::reified_arguments::ReifiedArguments,
    /// How the copy reads the entries of an enum its reified markers name.
    pub enum_entries: &'a dyn crate::jvm::reified_arguments::EnumEntriesSource,
    /// The caller's class-file version.
    pub version: crate::jvm::classfile::ClassFileVersion,
    /// The `@Metadata` stamp the caller writes.
    pub metadata_stamp: crate::jvm::classfile::MetadataStamp,
    /// The call's inline lambdas the constructor call passes, which the copy inlines.
    pub lambdas: &'a [ObjectLambda<'a>],
    /// The constructor arguments that pass a function value of an inline suspend parameter the
    /// call does not inline, each of whose invokes the copy's suspend methods mark as a
    /// suspension point.
    pub suspend_values: &'a [usize],
    /// The caller's source map, which the lambdas' lines are lines of.
    pub caller_lines: &'a SourceMap,
    /// Which classes the original names are regenerated in turn.
    pub classes: &'a dyn ClassRoles,
    /// The caller's value classes, which the copy's code boxes like the caller's.
    pub value_classes: &'a Rc<ValueClassDescriptors>,
    /// The caller's optimizer quirks, which the copy's code is optimized under like the caller's.
    pub optimizer_quirks: crate::kotlin_version::ReferenceProfile,
    /// The state machine whose continuation this copy is, when it is the continuation of a copied
    /// suspend method (`isContinuation`).
    pub continuation: Option<&'a ContinuationMachine>,
    /// The inlined callee is the call site's module's, whose nested objects a copy reuses unless
    /// it must specialize them (kotlinc's `sameModule`).
    pub same_module: bool,
    /// The reference release's defects the copy reproduces.
    pub reference: crate::kotlin_version::ReferenceProfile,
}

/// How a `$$forInline` method of the original becomes its copy's method with a state machine.
enum MachineRebuild {
    /// A named suspend method's: its continuation `original` is regenerated as `copy`.
    Named { original: String, copy: String },
    /// A suspend lambda's `invokeSuspend`, whose class is its own continuation.
    Lambda,
}

/// A transformed method awaiting its class visitor. Kotlin 2.5 writes deferred fields before
/// the methods whose transformation discovered the fields' linked classifier names.
enum PreparedMethod {
    Copied(ClassMethod),
    Transformed(ClassMethod),
    SuspendLambda(ClassMethod, Box<ContinuationMachine>),
    /// The `$$forInline` copy kept beside the machine rebuilt from it, which follows that machine.
    KeptForInline(ClassMethod),
}

/// The regenerated class.
#[derive(Debug)]
pub struct Regenerated {
    pub bytes: Vec<u8>,
    /// The regenerated constructor's descriptor, which the call site now calls.
    pub constructor_desc: String,
    /// The order the constructor takes the call's lambdas' captured values in, as positions in
    /// the call's lambdas.
    pub lambda_order: Vec<usize>,
    /// A method of the copy still calls `reifiedOperationMarker`.
    pub reified_parameters_remain: bool,
    /// The classes the copy regenerated in turn: the continuations of its suspend methods.
    pub nested: Vec<(String, Vec<u8>)>,
    /// The SAM wrappers the copy's methods construct, copied into the calling class. The calling
    /// class shares one copy of each among its inline calls, so the call site writes only the
    /// first.
    pub sam_wrappers: Vec<SamWrapperCopy>,
}

/// A SAM wrapper copied into the calling class.
#[derive(Debug)]
pub struct SamWrapperCopy {
    /// The wrapper the inline body constructs.
    pub original: String,
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The field an object stores its enclosing instance in (`AsmUtil.CAPTURED_THIS_FIELD`).
const CAPTURED_THIS_FIELD: &str = "this$0";

/// `isCapturedFieldName`: a field an object's constructor fills from a captured value.
pub(super) fn is_captured_field_name(name: &str) -> bool {
    name.starts_with('$') && !name.starts_with("$$") && name != "$assertionsDisabled"
        || name == CAPTURED_THIS_FIELD
        || name == "receiver$0"
}

/// Copy `regeneration.original` as `regeneration.new_class`, whose own regenerated classes are
/// named by `names`.
pub fn regenerate(
    regeneration: &Regeneration<'_>,
    names: &mut NameGenerator,
) -> Result<Regenerated, RegenerationError> {
    let original = regeneration.original;
    let old = original.name.as_str();
    let new = regeneration.new_class;
    let (constructor, methods) = split_constructor(original)?;
    let for_inline = suspend_methods::ForInlineCopies::of(&methods);
    // The continuation each `$$forInline` copy builds, which the copy names in place of a nested
    // object of its own.
    let mut continuations = Vec::new();
    for method in &methods {
        if suspend_methods::is_lambda_machine(original, method) {
            continue;
        }
        if let (Some(_), Some(code)) = (
            suspend_methods::for_inline_original(&method.name),
            &method.code,
        ) {
            let continuation = suspend_methods::fake_continuation_class(code)?.ok_or(
                RegenerationError::Unsupported("a $$forInline method without a continuation"),
            )?;
            continuations.push(continuation.to_string());
        }
    }
    // `newStateMachineForLambda`: a suspend lambda with an `invokeSuspend$$forInline` copy is
    // its own continuation, its machine rebuilt over that copy.
    let lambda_machine = methods
        .iter()
        .any(|method| suspend_methods::is_lambda_machine(original, method));
    check_supported(
        original,
        regeneration.continuation.is_some(),
        lambda_machine,
        regeneration.lambdas.is_empty(),
    )?;
    // The spill fields the lambda's class keeps its parameters in (`initialVarsCountByType`), which
    // its `$$forInline` copy reads back: the rebuilt machine reuses them.
    let parameter_spill_fields = methods
        .iter()
        .filter(|method| suspend_methods::is_lambda_machine(original, method))
        .filter_map(|method| method.code.as_ref())
        .map(|code| suspend_methods::parameter_spill_fields(code, old))
        .next()
        .unwrap_or_default();
    let mut remapper = TypeRemapper::with_type_arguments(regeneration.type_arguments);
    for (original, copy) in regeneration.prior_classes {
        remapper.add_mapping(original, copy);
    }
    remapper.add_mapping(old, new);

    let super_name = original
        .super_name
        .as_deref()
        .ok_or(RegenerationError::Unsupported(
            "a class without a superclass",
        ))?;
    let signature = original
        .signature
        .as_deref()
        .map(|s| remapper.map_signature(s))
        .transpose()?;
    let mut cw =
        ClassWriter::new_generic(new, signature.as_deref(), &remapper.map_type(super_name)?);
    if let Some(signature) = &signature {
        cw.set_signature(signature);
    }
    cw.set_value_classes(Rc::clone(regeneration.value_classes));
    cw.set_optimizer_quirks(Some(regeneration.optimizer_quirks));
    cw.set_access(original.access);
    if original.deprecated {
        cw.set_deprecated();
    }
    cw.set_major(original.major.max(regeneration.version.major));
    cw.set_preview(regeneration.version.preview);
    for interface in &original.interfaces {
        cw.add_interface(&remapper.map_type(interface)?);
    }
    cw.keep_visited_inner_classes();
    // The original's own `EnclosingMethod`, passed through before the transformer replaces it.
    if let Some(outer) = &original.outer_class {
        cw.seed_class(&remapper.map_type(&outer.owner)?);
        if let Some((name, desc)) = &outer.method {
            cw.seed_name_and_type(name, &remapper.map_desc(desc)?);
        }
    }
    let mut metadata = None;
    for (annotations, visible) in [
        (&original.visible_annotations, true),
        (&original.invisible_annotations, false),
    ] {
        for annotation in annotations {
            match annotation.desc.as_str() {
                METADATA_DESC => metadata = Some(annotation),
                // The copy's map is written with the class; kotlinc drops the original's.
                SOURCE_DEBUG_EXTENSION_DESC => {}
                // So is a continuation's `@DebugMetadata`: its machine's, which a copy built for
                // a suspend method or a suspend lambda's rebuilt machine writes anew, and which a
                // copied continuation does not keep.
                DEBUG_METADATA_DESC
                    if regeneration.continuation.is_some()
                        || lambda_machine
                        || is_continuation_not_lambda(original) => {}
                _ => {
                    let mut annotation = annotation.clone();
                    remapper.remap_annotation(&mut annotation)?;
                    cw.add_copied_class_annotation(&annotation, visible);
                }
            }
        }
    }
    let declared_fields_before_constructor = regeneration
        .reference
        .has(crate::kotlin_version::Quirk::InlineObjectDeclaredFieldsLeadConstructor);
    let mut declared_fields = original
        .fields
        .iter()
        .filter(|field| !is_captured_field_name(&field.name))
        .cloned()
        .collect::<Vec<_>>();
    if declared_fields_before_constructor {
        for field in &mut declared_fields {
            remap_declared_field(field, &mut remapper)?;
            cw.add_copied_field(field)
                .map_err(RegenerationError::Copy)?;
        }
    }

    let mut lines = CopiedLines::of(original, regeneration.caller_lines)?;
    let constructor_code = constructor
        .code
        .as_ref()
        .ok_or(RegenerationError::Unsupported("a constructor without code"))?;
    // An object a copy's method constructs is called with the copy's types already in place: one
    // that captures the copy as its outer instance passes the copy where the original took its
    // original. The constructor is planned from the original's own descriptor, then renamed.
    if constructor.desc != regeneration.constructor_desc
        && remapper.map_desc(&constructor.desc)? != regeneration.constructor_desc
    {
        return Err(RegenerationError::Unsupported(
            "a constructor called through another descriptor",
        ));
    }
    let call_desc = constructor.desc.as_str();
    let mut constructor_code = constructor_code.clone();
    let mut reified_parameters_remain = specialize_copied(&mut constructor_code, regeneration)?;
    let declared: Vec<DeclaredCapture<'_>> = original
        .fields
        .iter()
        .filter(|field| is_captured_field_name(&field.name))
        .map(|field| DeclaredCapture {
            name: &field.name,
            desc: &field.desc,
        })
        .collect();
    let mut plan = constructor::extract(&constructor_code, old, &declared, call_desc)?;
    // Preserve the original constructor frame before lambda fields are removed.
    let suspend_value_fields = plan.argument_fields(call_desc, regeneration.suspend_values)?;
    let PlannedLambdas {
        lambdas,
        order: lambda_order,
        renamed_outer,
        constructor_reads: constructor_reads_lambda,
    } = plan_lambdas(&mut plan, old, call_desc, regeneration)?;
    plan.desc = remapper.map_desc(&plan.desc)?;
    for field in &mut plan.fields {
        field.desc = remapper.map_desc(&field.desc)?;
    }
    // `generateConstructorAndFields`: the constructor is declared, then each captured field, then
    // the constructor's body is written.
    cw.seed_utf8("<init>");
    cw.seed_utf8(&plan.desc);
    for field in &plan.fields {
        cw.add_copied_field(&FieldNode {
            access: CAPTURED_FIELD_ACCESS,
            name: field.name.clone(),
            desc: field.desc.clone(),
            signature: None,
            value: None,
            visible_annotations: Vec::new(),
            invisible_annotations: Vec::new(),
            deprecated: false,
        })
        .map_err(RegenerationError::Copy)?;
    }
    // kotlinc's `MethodInliner` transforms the constructor first: the objects it constructs are
    // the copy's first ones, enclosed by the new constructor, and a lambda it invokes while the
    // object is initialized is inlined there.
    let mut nested = Vec::new();
    let mut already_regenerated = Vec::new();
    let mut field_retypes: Vec<(String, String)> = Vec::new();
    let mut sam_wrappers = Vec::new();
    // The originals of the SAM wrappers and nested objects the copy's methods regenerated.
    let mut regenerated_singletons = Vec::<String>::new();
    let regenerates_objects = plan.body.instructions().any(|insn| {
        references_other_regenerated_class(insn, regeneration.classes, old, &continuations)
    });
    let body = if regenerates_objects || constructor_reads_lambda {
        let mut body = plan.body.clone();
        body.desc.clone_from(&plan.desc);
        let mut objects = NestedObjects {
            regeneration,
            names: &mut *names,
            own_constructor: &plan.desc,
            method: "<init>",
            descriptor: &plan.desc,
            renamed: Vec::new(),
            singletons: Vec::new(),
            classes: Vec::new(),
            sam_wrappers: Vec::new(),
            reified_parameters_remain: false,
            already: &mut already_regenerated,
        };
        let body = transform_method(
            body,
            new,
            lambda_inlining::MethodRole {
                for_inline: false,
                keep_unmarked: false,
                in_inline_function: regeneration.call_site.public_inline_scope,
            },
            &lambdas,
            &mut remapper,
            &mut lines,
            &mut objects,
        )?
        .node;
        field_retypes.extend(objects.renamed.iter().cloned());
        nested.extend(objects.classes);
        sam_wrappers.extend(objects.sam_wrappers);
        regenerated_singletons.extend(objects.singletons);
        reified_parameters_remain |= objects.reified_parameters_remain;
        body
    } else {
        copy_body(&plan.body, &remapper, &mut lines)?
    };
    let body = plan.assemble(new, body);
    cw.add_copied_method(&ClassMethod {
        access: constructor.access,
        name: "<init>".to_string(),
        desc: plan.desc.clone(),
        signature: None,
        exceptions: Vec::new(),
        visible_annotations: Vec::new(),
        invisible_annotations: Vec::new(),
        visible_parameter_annotations: None,
        invisible_parameter_annotations: None,
        annotation_default: None,
        parameters: Vec::new(),
        deprecated: false,
        code: Some(body),
    })
    .map_err(RegenerationError::Copy)?;

    // The suspend lambda fields the copy inlines.
    // The continuations of copies that need none, whose `InnerClasses` rows go with them.
    let mut dropped_continuations = Vec::new();
    let mut prepared_methods = Vec::new();
    for method in methods {
        if for_inline.skips(method) {
            continue;
        }
        let mut method = method.clone();
        if let Some(code) = &mut method.code {
            reified_parameters_remain |= specialize_copied(code, regeneration)?;
            if method.name == "<clinit>" {
                // kotlinc's copy of a class whose own type names a reified parameter initializes
                // its singleton unguarded: the site that loads it carries the marker when a
                // parameter remains for an enclosing inline function.
                code.nodes.retain(|node| {
                    !matches!(node, Node::Insn(insn) if super::object_regeneration::is_need_class_reification(insn))
                });
            }
        }
        check_captured_field_accesses(&method, old, &declared)?;
        if let (Some(renamed), Some(code)) = (&renamed_outer, &mut method.code) {
            constructor::rename_field(code, old, CAPTURED_THIS, renamed);
        }
        // The continuation a `$$forInline` copy builds is regenerated as the copy's next object
        // when the inliner meets its construction.
        let machine = match (
            suspend_methods::for_inline_original(&method.name),
            &method.code,
        ) {
            (Some(_), Some(_)) if suspend_methods::is_lambda_machine(original, &method) => {
                Some(MachineRebuild::Lambda)
            }
            (Some(_), Some(code)) => {
                let original = suspend_methods::fake_continuation_class(code)?
                    .ok_or(RegenerationError::Unsupported(
                        "a $$forInline method without a continuation",
                    ))?
                    .to_string();
                let copy = names.next_object().class().to_string();
                // The method's construction of its continuation names the copy; the copy is its
                // own regeneration (`isAlreadyRegenerated`), whatever else knows the class.
                already_regenerated.push(AlreadyRegenerated {
                    original: copy.clone(),
                    constructor_desc: None,
                    object: RegeneratedObject {
                        name: copy.clone(),
                        constructor_desc: String::new(),
                        lambda_order: Vec::new(),
                        reified_parameters_remain: false,
                    },
                });
                remapper.add_mapping(&original, &copy);
                Some(MachineRebuild::Named { original, copy })
            }
            _ => None,
        };
        remap_declaration(&mut method, &mut remapper)?;
        let mut kept_for_inline = None;
        if let Some(code) = &method.code {
            // kotlinc's `MethodInliner` transforms every method of a copy: one that reads an inlined
            // lambda, or names an object the copy regenerates in turn (a reified lambda nested in
            // it), has its objects regenerated as the copy's next ones.
            let regenerates_objects = lambda_inlining::reads_lambda(code, &lambdas)
                || code.instructions().any(|insn| {
                    references_other_regenerated_class(
                        insn,
                        regeneration.classes,
                        old,
                        &continuations,
                    )
                });
            let keeps_for_inline = machine.is_some() && regeneration.call_site.public_inline_scope;
            let mut unmarked = None;
            let mut code = if regenerates_objects {
                let mut objects = NestedObjects {
                    regeneration,
                    names: &mut *names,
                    own_constructor: &plan.desc,
                    method: suspend_methods::for_inline_original(&method.name)
                        .unwrap_or(&method.name),
                    descriptor: &method.desc,
                    renamed: Vec::new(),
                    singletons: Vec::new(),
                    classes: Vec::new(),
                    sam_wrappers: Vec::new(),
                    reified_parameters_remain: false,
                    already: &mut already_regenerated,
                };
                let inlined = transform_method(
                    code.clone(),
                    new,
                    lambda_inlining::MethodRole {
                        for_inline: machine.is_some(),
                        keep_unmarked: keeps_for_inline,
                        in_inline_function: regeneration.call_site.public_inline_scope,
                    },
                    &lambdas,
                    &mut remapper,
                    &mut lines,
                    &mut objects,
                )?;
                field_retypes.extend(objects.renamed.iter().cloned());
                nested.extend(objects.classes);
                sam_wrappers.extend(objects.sam_wrappers);
                regenerated_singletons.extend(objects.singletons);
                reified_parameters_remain |= objects.reified_parameters_remain;
                unmarked = inlined.unmarked;
                inlined.node
            } else {
                copy_body(code, &remapper, &mut lines)?
            };
            // A call written in an inline function keeps the `$$forInline` copy beside the machine
            // rebuilt from it: the function's own callers inline it again.
            if keeps_for_inline {
                let mut kept = unmarked.unwrap_or_else(|| code.clone());
                if matches!(machine, Some(MachineRebuild::Named { .. })) {
                    suspend_methods::finish_kept_copy(&mut kept)?;
                }
                kept_for_inline = Some(ClassMethod {
                    code: Some(kept),
                    signature: None,
                    ..method.clone()
                });
            }
            // `surroundInvokesWithSuspendMarkersIfNeeded`: the machine a `$$forInline` copy is
            // rebuilt into suspends at each invoke of a function value the call does not inline.
            if machine.is_some() {
                super::suspend_invoke_markers::surround_field_invokes(
                    &mut code,
                    new,
                    &suspend_value_fields,
                )
                .map_err(|error| RegenerationError::Inlining(Box::new(error)))?;
            }
            method.code = Some(code);
        }
        let Some(machine) = machine else {
            prepared_methods.push(PreparedMethod::Copied(method));
            continue;
        };
        // The copy is the method itself, its state machine built over the inlined body.
        let name = suspend_methods::for_inline_original(&method.name)
            .unwrap_or_default()
            .to_string();
        let mut body = method
            .code
            .take()
            .unwrap_or_else(|| unreachable!("a $$forInline copy has code"));
        body.name.clone_from(&name);
        method.name = name;
        let (original_continuation, continuation) = match machine {
            MachineRebuild::Lambda => {
                // `newStateMachineForLambda`: the lambda is its own continuation.
                let (body, machine) = suspend_methods::transform_lambda(
                    body,
                    new,
                    &parameter_spill_fields,
                    &regeneration.call_site.source,
                )?;
                method.code = Some(body);
                prepared_methods.push(PreparedMethod::SuspendLambda(method, Box::new(machine)));
                prepared_methods.extend(kept_for_inline.map(PreparedMethod::KeptForInline));
                continue;
            }
            MachineRebuild::Named { original, copy } => (original, copy),
        };
        // `newStateMachineForNamedFunction`.
        let (body, machine) =
            suspend_methods::transform(body, new, &continuation, &regeneration.call_site.source)?;
        method.code = Some(body);
        let (method_name, method_desc) = (method.name.clone(), method.desc.clone());
        prepared_methods.push(PreparedMethod::Transformed(method));
        let keeps_continuation = kept_for_inline.is_some();
        prepared_methods.extend(kept_for_inline.map(PreparedMethod::KeptForInline));
        let machine = match machine {
            Some(machine) => Some(machine),
            // The copy it keeps still constructs the continuation.
            None if keeps_continuation => None,
            None => {
                dropped_continuations.push(original_continuation);
                continue;
            }
        };
        // The continuation is regenerated as a class of the copy's, enclosed by the method its
        // machine belongs to.
        let bytes = regeneration
            .classes
            .class_file(&original_continuation)
            .ok_or(RegenerationError::Unsupported(
                "a continuation whose class file is not on the classpath",
            ))?;
        let original_continuation = ClassNode::read(&bytes)
            .map_err(|_| RegenerationError::Unsupported("a continuation that does not read"))?;
        let constructor_desc = split_constructor(&original_continuation)?.0.desc.clone();
        let mut prior_classes = regeneration.prior_classes.to_vec();
        prior_classes.push((old.to_string(), new.to_string()));
        let regenerated = regenerate(
            &Regeneration {
                original: &original_continuation,
                new_class: &continuation,
                constructor_desc: &constructor_desc,
                call_site: CallSite {
                    owner: new,
                    method: &method_name,
                    descriptor: &method_desc,
                    public_inline_scope: regeneration.call_site.public_inline_scope,
                    source: regeneration.call_site.source,
                },
                prior_classes: &prior_classes,
                lambdas: &[],
                suspend_values: &[],
                continuation: machine.as_ref(),
                ..*regeneration
            },
            names
                .object(&continuation)
                .unwrap_or_else(|| unreachable!("the continuation's name was taken")),
        )?;
        nested.extend(regenerated.nested);
        sam_wrappers.extend(regenerated.sam_wrappers);
        nested.push((continuation, regenerated.bytes));
    }

    let fields_follow_nested_copies = !regeneration
        .reference
        .has(crate::kotlin_version::Quirk::InlineObjectFieldKeepsOriginalNestedType);
    if !declared_fields_before_constructor {
        for field in &mut declared_fields {
            remap_declared_field(field, &mut remapper)?;
            field.desc = retype_declared_field(&field.desc, &field_retypes);
            field.signature = field
                .signature
                .as_deref()
                .map(|signature| retype_declared_field(signature, &field_retypes));
            cw.add_copied_field(field)
                .map_err(RegenerationError::Copy)?;
        }
    }
    let mut prepared_methods = prepared_methods.into_iter().peekable();
    while let Some(method) = prepared_methods.next() {
        // The `$$forInline` copy a machine was rebuilt from is written first.
        let kept = match prepared_methods.peek() {
            Some(PreparedMethod::KeptForInline(_)) => match prepared_methods.next() {
                Some(PreparedMethod::KeptForInline(kept)) => Some(kept),
                _ => None,
            },
            _ => None,
        };
        if let Some(kept) = &kept {
            let (PreparedMethod::Copied(declared)
            | PreparedMethod::Transformed(declared)
            | PreparedMethod::SuspendLambda(declared, _)
            | PreparedMethod::KeptForInline(declared)) = &method;
            cw.seed_utf8(&declared.name);
            cw.seed_utf8(&declared.desc);
            if let Some(signature) = &declared.signature {
                cw.seed_utf8(signature);
            }
            cw.add_copied_kept_for_inlining_method(kept)
                .map_err(RegenerationError::Copy)?;
        }
        match method {
            PreparedMethod::Copied(method) => cw.add_copied_method(&method),
            PreparedMethod::KeptForInline(method) => {
                cw.add_copied_kept_for_inlining_method(&method)
            }
            PreparedMethod::Transformed(method) => cw.add_copied_transformed_method(&method),
            PreparedMethod::SuspendLambda(method, machine) => {
                // The transformer runs after the visitor declares the method, then adds spill
                // fields and `DebugMetadata` before it writes the body.
                cw.seed_utf8(&method.name);
                cw.seed_utf8(&method.desc);
                if let Some(signature) = &method.signature {
                    cw.seed_utf8(signature);
                }
                add_spill_fields(&mut cw, original, &machine);
                cw.set_debug_metadata(&machine.debug_metadata);
                cw.add_copied_transformed_method(&method)
            }
        }
        .map_err(RegenerationError::Copy)?;
        if kept.is_some() {
            cw.declare_last_method_after_previous();
        }
    }
    // Fixing the nested-type defect on an older compiler keeps that release's field visit order.
    if declared_fields_before_constructor && fields_follow_nested_copies {
        for (index, field) in declared_fields.iter().enumerate() {
            let desc = retype_declared_field(&field.desc, &field_retypes);
            let signature = field
                .signature
                .as_deref()
                .map(|signature| retype_declared_field(signature, &field_retypes));
            if desc != field.desc || signature != field.signature {
                cw.retype_copied_field(index, &desc, signature.as_deref());
            }
        }
    }

    if !lines.lineless {
        cw.set_source_file(original.source_file.clone());
        cw.set_source_map(lines.map);
    }
    let keep_original_singletons = regeneration
        .reference
        .has(crate::kotlin_version::Quirk::InlineObjectInnerClassKeepsOriginalSingletonName);
    let keep_original_sam_wrappers = regeneration
        .reference
        .has(crate::kotlin_version::Quirk::InlineObjectInnerClassKeepsOriginalSamWrapperName);
    for inner in &original.inner_classes {
        if dropped_continuations.contains(&inner.name) {
            continue;
        }
        // Older compilers leave the producer's names in some rows even though the regenerated
        // code constructs the copies. All other rows follow the same remapping as the code.
        let keep_original = (keep_original_singletons
            && regenerated_singletons.contains(&inner.name))
            || (keep_original_sam_wrappers
                && sam_wrappers
                    .iter()
                    .any(|wrapper| wrapper.original == inner.name));
        let spec = InnerClassSpec {
            inner: if keep_original {
                inner.name.clone()
            } else {
                remapper.map_type(&inner.name)?
            },
            outer: if keep_original {
                inner.outer_name.clone()
            } else {
                inner
                    .outer_name
                    .as_deref()
                    .map(|outer| remapper.map_type(outer))
                    .transpose()?
            },
            name: inner.inner_name.as_deref().map(|simple| {
                if keep_original {
                    simple.to_string()
                } else {
                    remapper.map_inner_class_name(&inner.name, simple)
                }
            }),
            access: inner.access,
        };
        cw.add_visited_inner_class(spec);
    }
    if let Some(metadata) = metadata {
        write_metadata(&mut cw, metadata, old, regeneration)?;
    }
    let call_site = regeneration.call_site;
    cw.seed_class(call_site.owner);
    cw.seed_name_and_type(call_site.method, call_site.descriptor);
    cw.set_enclosure(
        call_site.owner,
        Some((call_site.method, call_site.descriptor)),
    );
    // The machine's spill fields and `@DebugMetadata`, which the transformer adds to the
    // continuation once it built the machine. A spill field the original's own machine declared
    // is already copied.
    if let Some(machine) = regeneration.continuation {
        add_spill_fields(&mut cw, original, machine);
        cw.set_debug_metadata(&machine.debug_metadata);
    }
    cw.intern_source_and_map();
    Ok(Regenerated {
        bytes: cw.finish(),
        constructor_desc: plan.desc,
        lambda_order,
        reified_parameters_remain,
        nested,
        sam_wrappers,
    })
}

fn remap_declared_field(
    field: &mut FieldNode,
    remapper: &mut TypeRemapper,
) -> Result<(), RegenerationError> {
    field.desc = remapper.map_desc(&field.desc)?;
    field.signature = field
        .signature
        .as_deref()
        .map(|signature| remapper.map_signature(signature))
        .transpose()?;
    for annotation in field
        .visible_annotations
        .iter_mut()
        .chain(&mut field.invisible_annotations)
    {
        remapper.remap_annotation(annotation)?;
    }
    Ok(())
}

fn retype_declared_field(text: &str, nested_copies: &[(String, String)]) -> String {
    nested_copies
        .iter()
        .fold(text.to_string(), |text, (from, to)| {
            text.replace(&format!("L{from};"), &format!("L{to};"))
        })
}

/// Declare the spill fields `machine` needs that the original did not already declare, which the
/// copy carries over: a suspend lambda's parameters, or the original machine's own.
fn add_spill_fields(cw: &mut ClassWriter, original: &ClassNode, machine: &ContinuationMachine) {
    for field in &machine.fields {
        let copied = original
            .fields
            .iter()
            .any(|own| own.name == field.name && own.desc == field.descriptor);
        if !copied {
            cw.add_field_sig(0, &field.name, &field.descriptor, None);
        }
    }
}

/// Specialize `body`'s reified markers. `true` when a marker remains for an enclosing inline
/// function to specialize in turn.
fn specialize_copied(
    body: &mut MethodNode,
    regeneration: &Regeneration<'_>,
) -> Result<bool, RegenerationError> {
    super::reified::specialize(
        body,
        regeneration.reified,
        &mut crate::jvm::reified_arguments::SharedEnumEntriesReads(regeneration.enum_entries),
    )
    .map_err(|error| RegenerationError::Inlining(Box::new(error)))?;
    Ok(super::reified::has_reified_markers(body))
}

/// A method's descriptor, signature and annotations as the copy declares them.
fn remap_declaration(
    method: &mut ClassMethod,
    remapper: &mut TypeRemapper,
) -> Result<(), RegenerationError> {
    method.desc = remapper.map_desc(&method.desc)?;
    method.signature = method
        .signature
        .take()
        .map(|s| remapper.map_signature(&s))
        .transpose()?;
    for annotation in method
        .visible_annotations
        .iter_mut()
        .chain(&mut method.invisible_annotations)
        .chain(
            method
                .visible_parameter_annotations
                .iter_mut()
                .flatten()
                .flatten(),
        )
        .chain(
            method
                .invisible_parameter_annotations
                .iter_mut()
                .flatten()
                .flatten(),
        )
    {
        remapper.remap_annotation(annotation)?;
    }
    Ok(())
}

/// What [`plan_lambdas`] decided for the call's lambdas.
#[derive(Default)]
struct PlannedLambdas<'a> {
    /// The lambdas, in the order the copy's constructor takes their captured values.
    lambdas: Vec<FieldLambda<'a>>,
    /// That order, as positions in the call's lambdas.
    order: Vec<usize>,
    /// The object's own outer instance's new name, when a lambda captures one too.
    renamed_outer: Option<String>,
    /// Whether what is left of the original constructor reads a lambda.
    constructor_reads: bool,
}

/// The lambdas the copy inlines, each with the original's field for it and the copy's fields for
/// its captured values, which `plan` now takes in the lambdas' place
/// (`extractParametersMappingAndPatchConstructor`). A captured value's field is named after it with
/// `$inlined` added, numbered when that name is taken (`getNewFieldName`, `addUniqueField`): every
/// field the original declares is taken first, as kotlinc's `visitField` records each one it
/// copies before the constructor is patched, and a numbered name the class already holds is
/// skipped ([`FieldNames`]), where kotlinc would declare it twice. A captured outer instance keeps `this$0`:
/// the constructor takes it once per lambda and stores the first ([`constructor::Constructor::inline_lambdas`]).
///
/// The object's own outer instance, when a lambda captures one too, is renamed `this$0$inline_fun`
/// (`INLINE_FUN_THIS_0_SUFFIX`), in the plan and in what is left of the original constructor of
/// `old`: the two can be different objects, even of the same type. That new name is returned for
/// the copy's methods to read.
fn plan_lambdas<'a>(
    plan: &mut constructor::Constructor,
    old: &str,
    call_desc: &str,
    regeneration: &Regeneration<'a>,
) -> Result<PlannedLambdas<'a>, RegenerationError> {
    if regeneration.lambdas.is_empty() {
        return Ok(PlannedLambdas::default());
    }
    let mut names = FieldNames::of(regeneration.original, regeneration.reference);
    let lambdas_capture_outer = regeneration.lambdas.iter().any(|passed| {
        passed
            .lambda
            .capture_names
            .iter()
            .any(|name| name.as_deref() == Some(CAPTURED_THIS))
    });
    let mut renamed_outer = None;
    if lambdas_capture_outer {
        if let Some(own) = plan
            .fields
            .iter_mut()
            .find(|field| field.name == CAPTURED_THIS)
        {
            let renamed = names.allocate(&format!("{CAPTURED_THIS}{INLINE_FUN_THIS_0_SUFFIX}"));
            constructor::rename_field(&mut plan.body, old, CAPTURED_THIS, &renamed);
            own.name.clone_from(&renamed);
            renamed_outer = Some(renamed);
        }
    }
    let arguments: Vec<usize> = regeneration
        .lambdas
        .iter()
        .map(|passed| passed.argument)
        .collect();
    let order = plan.lambda_order(call_desc, &arguments)?;
    let arguments: Vec<usize> = order.iter().map(|&position| arguments[position]).collect();
    let mut lambdas = Vec::with_capacity(regeneration.lambdas.len());
    for passed in order
        .iter()
        .map(|&position| &regeneration.lambdas[position])
    {
        let types = passed
            .lambda
            .captured_types()
            .ok_or(RegenerationError::Unsupported(
                "a malformed lambda descriptor",
            ))?;
        if types.len() != passed.lambda.capture_names.len() {
            return Err(RegenerationError::Unsupported(
                "a lambda whose captured values are not all named",
            ));
        }
        let mut captured = Vec::with_capacity(types.len());
        for (name, desc) in passed.lambda.capture_names.iter().zip(types) {
            let name = name.as_deref().ok_or(RegenerationError::Unsupported(
                "a lambda capturing a value the port does not name",
            ))?;
            if name == CAPTURED_THIS {
                captured.push((name.to_string(), desc));
                continue;
            }
            captured.push((names.allocate(&format!("{name}$inlined")), desc));
        }
        lambdas.push(FieldLambda {
            field: String::new(),
            lambda: passed.lambda,
            captured,
        });
    }
    let recaptured: Vec<(String, String)> = lambdas
        .iter()
        .flat_map(|lambda| lambda.captured.iter().cloned())
        .collect();
    let (fields, constructor_reads) =
        plan.inline_lambdas(old, call_desc, &arguments, &recaptured)?;
    for (lambda, field) in lambdas.iter_mut().zip(fields) {
        lambda.field = field;
    }
    Ok(PlannedLambdas {
        lambdas,
        order,
        renamed_outer,
        constructor_reads,
    })
}

/// Refuse what the ported stages do not regenerate yet.
fn check_supported(
    original: &ClassNode,
    continuation: bool,
    lambda_machine: bool,
    specialization_only: bool,
) -> Result<(), RegenerationError> {
    // A continuation copied for a suspend method's machine is one coroutine the port regenerates,
    // and a suspend lambda whose machine is rebuilt over its `invokeSuspend$$forInline` another.
    // A suspend lambda the call passes no lambda to is the third: its copy only specializes its
    // reified operations, so its machine and `@DebugMetadata` stay as they are. The continuation of
    // a suspend method a regenerated object declares is the fourth: kotlinc never builds a machine
    // for a continuation (`isContinuationNotLambda`), so it is copied like any object, without
    // its `@DebugMetadata`.
    let regenerated_coroutine = (continuation
        && original.super_name.as_deref() == Some(CONTINUATION_IMPL))
        || lambda_machine
        || (specialization_only
            && !continuation
            && original.super_name.as_deref() == Some(SUSPEND_LAMBDA))
        || (specialization_only && is_continuation_not_lambda(original));
    if !regenerated_coroutine
        && original
            .super_name
            .as_deref()
            .is_some_and(|name| name.starts_with(COROUTINE_BASE_PACKAGE))
    {
        return Err(RegenerationError::Unsupported("a coroutine"));
    }
    // A copied continuation's `@DebugMetadata` is the copy's machine's, written anew.
    if !regenerated_coroutine
        && original
            .visible_annotations
            .iter()
            .any(|annotation| annotation.desc == DEBUG_METADATA_DESC)
    {
        return Err(RegenerationError::Unsupported("coroutine debug metadata"));
    }
    if original.source_file.is_none() && !regenerated_coroutine {
        return Err(RegenerationError::Unsupported(
            "a class without a source file",
        ));
    }
    Ok(())
}

/// kotlinc's `isContinuationNotLambda`: a continuation class, whose state machine is its suspend
/// method's, not its own.
fn is_continuation_not_lambda(original: &ClassNode) -> bool {
    original.super_name.as_deref().is_some_and(|name| {
        name.strip_prefix(COROUTINE_BASE_PACKAGE)
            .is_some_and(|name| name.ends_with("ContinuationImpl"))
    })
}

/// Whether `insn` constructs or loads an object other than `self_name` that a copy would
/// regenerate in turn. The class's own `<clinit>` constructs itself; that is the singleton, not a
/// nested object. Neither is the continuation of a suspend method, which its copy builds anew.
fn references_other_regenerated_class(
    insn: &Insn,
    classes: &dyn ClassRoles,
    self_name: &str,
    continuations: &[String],
) -> bool {
    let other = |name: &str| {
        name != self_name
            && !continuations
                .iter()
                .any(|continuation| continuation == name)
            && classes.is_regenerated(name)
    };
    match insn {
        Insn::Type { op: NEW, class } => other(class),
        Insn::Method {
            op: INVOKESPECIAL,
            owner,
            name,
            ..
        } => name == "<init>" && other(owner),
        Insn::Field {
            op: GETSTATIC,
            owner,
            name,
            ..
        } => name == "INSTANCE" && other(owner),
        _ => false,
    }
}

/// `code`, a method of the copy `new` with its types not yet renamed, as kotlinc's `MethodInliner`
/// transforms it: every `invoke` of one of `lambdas` becomes the lambda's body, and each object it
/// constructs that the copy regenerates in turn is regenerated into `objects`, whose originals the
/// method and the copy's later methods then name by their copies. `for_inline` says whether `code`
/// is a `$$forInline` copy ([`lambda_inlining::inline_into`]).
fn transform_method(
    mut code: MethodNode,
    new: &str,
    role: lambda_inlining::MethodRole,
    lambdas: &[FieldLambda<'_>],
    remapper: &mut TypeRemapper,
    lines: &mut CopiedLines,
    objects: &mut NestedObjects<'_, '_>,
) -> Result<lambda_inlining::Inlined, RegenerationError> {
    remapper.remap_method(&mut code)?;
    let caller_lines = objects.regeneration.caller_lines;
    let mut inlined =
        lambda_inlining::inline_into(&code, new, role, lambdas, lines, caller_lines, objects)?;
    for (original, copy) in &objects.renamed {
        remapper.add_mapping(original, copy);
    }
    // kotlinc writes a copy's methods through its remapping class builder once every one is
    // transformed, so a reference before an object's `new` (a suspend method's `instanceof` of its
    // continuation) names the copy too.
    remapper.remap_method(&mut inlined.node)?;
    if let Some(unmarked) = &mut inlined.unmarked {
        remapper.remap_method(unmarked)?;
    }
    Ok(inlined)
}

/// The original's one constructor and its other methods, in order.
fn split_constructor(
    original: &ClassNode,
) -> Result<(&ClassMethod, Vec<&ClassMethod>), RegenerationError> {
    let mut constructors = original.methods.iter().filter(|m| m.name == "<init>");
    let constructor = constructors.next().ok_or(RegenerationError::Unsupported(
        "a class without a constructor",
    ))?;
    if constructors.next().is_some() {
        return Err(RegenerationError::Unsupported("more than one constructor"));
    }
    let methods = original
        .methods
        .iter()
        .filter(|m| m.name != "<init>")
        .collect();
    Ok((constructor, methods))
}

/// Outside the constructor a captured field is read as `aload 0; getfield` of the original, which
/// kotlinc's field remapper folds and unfolds back to the same read of the copy. Any other access
/// (through an alias of `this`, an outer object, or a store) is remapped differently, which this
/// stage does not port.
fn check_captured_field_accesses(
    method: &ClassMethod,
    old: &str,
    declared: &[DeclaredCapture<'_>],
) -> Result<(), RegenerationError> {
    match &method.code {
        Some(code) if !constructor::reads_captured_fields_from_this(code, old, declared) => Err(
            RegenerationError::Unsupported("a captured field accessed other than from this"),
        ),
        _ => Ok(()),
    }
}

/// A body of the original as the copy carries it: every regenerated class renamed and every line
/// mapped through the copy's source map (`MethodInliner` over a `RegeneratedLambdaFieldRemapper`).
fn copy_body(
    body: &MethodNode,
    remapper: &TypeRemapper,
    lines: &mut CopiedLines,
) -> Result<MethodNode, RegenerationError> {
    let mut body = body.clone();
    remapper.remap_method(&mut body)?;
    // One `SourceMapCopier` per method: a line maps once and keeps that mapping.
    let mut mapped: HashMap<u16, u16> = HashMap::default();
    for entry in &mut body.nodes {
        if let Node::Line { line, .. } = entry {
            *line = match mapped.get(line) {
                Some(&known) => known,
                None => {
                    let to = lines.map(*line)?;
                    mapped.insert(*line, to);
                    to
                }
            };
        }
    }
    Ok(body)
}

/// `SourceMapper(debugFileName, originalSmap)` and the original map it copies lines out of.
struct CopiedLines {
    map: SourceMap,
    original: Option<DependencyMap>,
    source_file: String,
    path: String,
    /// The original has no line at all, nor a map: kotlinc's mapper then maps nothing, and the
    /// copy carries neither a `SourceFile` nor a map (a continuation's, which only forwards).
    lineless: bool,
}

impl CopiedLines {
    fn of(original: &ClassNode, caller: &SourceMap) -> Result<CopiedLines, RegenerationError> {
        let lineless = || CopiedLines {
            map: SourceMap::default(),
            original: None,
            path: original.name.clone(),
            source_file: String::new(),
            lineless: true,
        };
        let has_lines = || {
            original
                .methods
                .iter()
                .filter_map(|method| method.code.as_ref())
                .flat_map(|code| &code.nodes)
                .any(|entry| matches!(entry, Node::Line { .. }))
        };
        // A continuation kotlinc writes without a source file has no lines either.
        let Some(source_file) = original.source_file.clone() else {
            if original.source_debug.is_none() && !has_lines() {
                return Ok(lineless());
            }
            return Err(RegenerationError::Unsupported(
                "a class without a source file",
            ));
        };
        let (map, parsed) = match &original.source_debug {
            Some(text) => {
                let parsed = DependencyMap::parse(text)
                    .ok_or(RegenerationError::Unsupported("an unreadable source map"))?;
                let (path, lines) =
                    parsed
                        .source_info(&source_file)
                        .ok_or(RegenerationError::Unsupported(
                            "a source map without its own file",
                        ))?;
                (
                    SourceMap::for_regenerated_class(&source_file, path, lines),
                    Some(parsed),
                )
            }
            // `SMAP.identityMapping`: the class's own file, as far as its highest line.
            None => {
                let Some(lines) = original
                    .methods
                    .iter()
                    .filter_map(|method| method.code.as_ref())
                    .flat_map(|code| &code.nodes)
                    .filter_map(|entry| match entry {
                        Node::Line { line, .. } => Some(*line),
                        _ => None,
                    })
                    .max()
                else {
                    return Ok(CopiedLines {
                        source_file,
                        ..lineless()
                    });
                };
                (
                    SourceMap::for_regenerated_class(&source_file, &original.name, lines),
                    None,
                )
            }
        };
        // The calls an original already inlines stay named by its own debug stratum; the calls of
        // the lambdas expanded into it are the caller's.
        let map = match caller.call_owner() {
            Some((name, path)) if !parsed.as_ref().is_some_and(DependencyMap::has_call_sites) => {
                map.with_call_owner(name, path)
            }
            _ => map,
        };
        Ok(CopiedLines {
            map,
            original: parsed,
            path: original.name.clone(),
            source_file,
            lineless: false,
        })
    }

    /// `SourceMapCopier.mapLineNumber`.
    fn map(&mut self, line: u16) -> Result<u16, RegenerationError> {
        let unmapped = RegenerationError::Unsupported("a line the source map does not cover");
        let mapped = match &self.original {
            Some(original) => {
                let (name, path, source) = original.resolve(line).ok_or(unmapped.clone())?;
                let call_line = original.call_site(line).map(|(call_line, ..)| call_line);
                let (name, path) = (name.to_string(), path.to_string());
                self.map.map_copied_line(&name, &path, source, call_line)
            }
            None => self
                .map
                .map_copied_line(&self.source_file, &self.path, line, None),
        };
        mapped.ok_or(unmapped)
    }
}

/// `writeTransformedMetadata`: the original's kind and payload with the origin recorded, under the
/// caller's metadata version, public ABI only when the call is in a public inline function.
fn write_metadata(
    cw: &mut ClassWriter,
    metadata: &Annotation,
    old: &str,
    regeneration: &Regeneration<'_>,
) -> Result<(), RegenerationError> {
    let malformed = RegenerationError::Unsupported("unreadable @Metadata");
    let kind = metadata
        .value("k")
        .and_then(ElementValue::as_int)
        .ok_or(malformed.clone())?;
    let extra = metadata
        .value("xi")
        .and_then(ElementValue::as_int)
        .unwrap_or(0);
    let strings = |name| {
        metadata
            .value(name)
            .map(|value| value.as_strings().ok_or(malformed.clone()))
            .transpose()
    };
    // A synthetic class can carry only `k`/`mv`/`xi` (`filterIsInstance`'s singleton). kotlinc
    // still writes that header on the copy and records an origin only when `d1`/`d2` are present.
    let (d1, d2) = match (strings("d1")?, strings("d2")?) {
        (Some(d1), Some(d2)) => {
            let original = MetadataStrings { d1, d2 };
            let copy = record_origin_name(kind, &original, old)
                .map_err(RegenerationError::Metadata)?
                .unwrap_or(original);
            (copy.d1, copy.d2)
        }
        (None, None) => (Vec::new(), Vec::new()),
        _ => return Err(malformed),
    };
    let mut flags = extra & !METADATA_PUBLIC_ABI_FLAG;
    if regeneration.call_site.public_inline_scope {
        flags |= METADATA_PUBLIC_ABI_FLAG;
    }
    cw.set_kotlin_metadata(kind, regeneration.metadata_stamp, flags, &d1, &d2);
    Ok(())
}
