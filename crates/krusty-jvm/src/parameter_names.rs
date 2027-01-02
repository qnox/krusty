//! JVM projections of backend-neutral parameter identity and provenance.
//!
//! Kotlin metadata, local-variable tables, null assertions, and Java reflection do not share one
//! spelling contract. Keeping their projections separate prevents a physical JVM name from becoming
//! common-IR identity or leaking onto another class-file surface.

use crate::anonymous_context_labels;
use krusty::ir::{
    IrCapturedDeclaration, IrCapturingCallable, IrFile, IrGeneratedParameterRole, IrLambdaForm,
    IrParameterIdentity, IrParameterRole,
};
pub(super) use krusty::metadata::declaration_records::{parameter_name as metadata, DESTRUCTURED};

/// Name of a JVM `LocalVariableTable` entry, or `None` for a genuinely unnamed parameter.
pub(super) fn local_variable(
    identity: &IrParameterIdentity,
    function_name: &str,
) -> Option<String> {
    // kotlinc lifts a value a local function captures into a leading parameter named after it,
    // prefixed with `$`.
    if let (Some(name), IrParameterRole::CapturedValue { .. }) =
        (&identity.source_name, identity.role)
    {
        return Some(format!("${name}"));
    }
    // A local delegated property's storage parameter keeps its source spelling (`x$delegate`) and
    // kotlinc's local-variable `$` prefix. That role is checked before the plain source-name
    // return: the storage identity publishes a name, and the prefix is still part of the JVM name.
    if let IrParameterRole::Generated(IrGeneratedParameterRole::LocalDelegateStorage) =
        identity.role
    {
        return identity.source_name.as_ref().map(|name| format!("${name}"));
    }
    if let Some(name) = &identity.source_name {
        return Some(name.clone());
    }
    match identity.role {
        IrParameterRole::Value | IrParameterRole::ContextValue => None,
        // kotlinc writes no local-variable row for a parameter with a special name.
        IrParameterRole::UnusedValue | IrParameterRole::DestructuredValue => None,
        IrParameterRole::AnonymousContextParameter { .. } => None,
        IrParameterRole::ContextReceiver { ordinal } => {
            Some(format!("$context_receiver_{ordinal}"))
        }
        IrParameterRole::ExtensionReceiver => Some(format!("$this${function_name}")),
        // kotlinc `$`-prefixes the constructor parameter's own name.
        IrParameterRole::CapturedValue {
            capture:
                krusty::ir::IrValueCapture {
                    declaration: IrCapturedDeclaration::ScriptReceiver { ordinal },
                    ..
                },
            ..
        } => Some(format!("$$script_receiver_{}", ordinal + 1)),
        IrParameterRole::CapturedValue { ordinal, .. } => Some(format!("$capture{ordinal}")),
        IrParameterRole::CapturedReceiver { ordinal } => Some(format!("$this${ordinal}")),
        IrParameterRole::PropertySetterValue => Some("<set-?>".to_string()),
        IrParameterRole::Generated(role) => match role {
            IrGeneratedParameterRole::Positional { .. } => None,
            IrGeneratedParameterRole::Continuation => Some("$completion".to_string()),
            IrGeneratedParameterRole::ContinuationResult => Some("$result".to_string()),
            IrGeneratedParameterRole::ContinuationDispatchReceiver => Some("this$0".to_string()),
            IrGeneratedParameterRole::HolderReceiver => Some("$this".to_string()),
            // kotlinc names the parameter like the field it initializes.
            IrGeneratedParameterRole::OuterInstance => Some("this$0".to_string()),
            // kotlinc numbers a script's implicit receivers from one.
            IrGeneratedParameterRole::ScriptReceiver { ordinal } => {
                Some(format!("$script_receiver_{}", ordinal + 1))
            }
            IrGeneratedParameterRole::ValueClassCarrier => Some("arg0".to_string()),
            IrGeneratedParameterRole::ValueClassEqualsOperand { ordinal } => {
                Some(value_class_equals_operand(ordinal).to_string())
            }
            IrGeneratedParameterRole::AccessorValue { ordinal } => Some(format!("value{ordinal}")),
            IrGeneratedParameterRole::ReferenceInvokeValue { ordinal } => {
                Some(format!("p{ordinal}"))
            }
            IrGeneratedParameterRole::PropertyReferenceGetReceiver { ordinal } => {
                Some(format!("receiver{ordinal}"))
            }
            IrGeneratedParameterRole::ReferenceBoundReceiver => None,
            // kotlinc's built-in `FunctionN.invoke` numbers its parameters from one.
            IrGeneratedParameterRole::FunctionInvokeValue { ordinal } => {
                Some(format!("p{}", ordinal + 1))
            }
            IrGeneratedParameterRole::SamAdapterCapture { ordinal } => {
                Some(format!("$tmp{ordinal}"))
            }
            IrGeneratedParameterRole::SamAdapterValue { ordinal } => Some(format!("p{ordinal}")),
            IrGeneratedParameterRole::SuspendLambdaCreateValue => Some("value".to_string()),
            IrGeneratedParameterRole::InterfaceDelegationValue { ordinal } => {
                Some(format!("p{ordinal}"))
            }
            IrGeneratedParameterRole::LocalDelegateStorage => {
                identity.source_name.as_ref().map(|name| format!("${name}"))
            }
            IrGeneratedParameterRole::LocalDelegateDispatch => Some("this$0".to_string()),
            IrGeneratedParameterRole::DelegateMethodReceiver => Some("<this>".to_string()),
            // kotlinc writes no local-variable row for a mask parameter.
            IrGeneratedParameterRole::DefaultMask => None,
        },
    }
}

/// A value parameter of the generic `invoke` bridge kotlinc writes for a callable-reference class.
/// It numbers them from one, unlike the specialized `invoke` it bridges to; a suspend reference's
/// trailing continuation keeps its `$completion` name.
pub(super) fn reference_invoke_bridge_parameter(ordinal: u16, continuation: bool) -> String {
    if continuation {
        return "$completion".to_string();
    }
    format!("p{}", ordinal + 1)
}

/// The local created when an inline callable-reference invocation binds one adapter parameter.
/// Constructing the common identity here keeps the JVM spelling in the one projection boundary.
pub(super) fn inline_callable_reference_parameter(ordinal: u32) -> String {
    let identity = IrParameterIdentity::generated(
        IrGeneratedParameterRole::ReferenceInvokeValue { ordinal },
        None,
    );
    local_variable(&identity, "")
        .expect("an inline callable-reference parameter has a generated JVM name")
}

/// `LocalVariableTable` names of a suspend lambda class's generated `member`, formatted from the
/// parameter identities its realization recorded and checked against `physical_parameters`: a
/// captured value or receiver as its constructor parameter is spelled (`$receiver` where kotlinc's
/// receiver convention applies), the generated roles as they are spelled everywhere.
pub(super) fn suspend_lambda_member(
    ir: &IrFile,
    parameters: &crate::suspend::cps::SuspendLambdaParameters,
    member: crate::suspend::cps::SuspendLambdaMember,
    physical_parameters: &[krusty::types::Ty],
) -> Vec<String> {
    parameters
        .physical(member, physical_parameters.len())
        .iter()
        .map(|identity| match identity.role {
            IrParameterRole::CapturedValue { .. } | IrParameterRole::CapturedReceiver { .. } => {
                super::capture_names::suspend_lambda_capture(ir, parameters, identity).parameter
            }
            IrParameterRole::Generated(
                IrGeneratedParameterRole::Continuation
                | IrGeneratedParameterRole::SuspendLambdaCreateValue
                | IrGeneratedParameterRole::FunctionInvokeValue { .. },
            ) => local_variable(identity, "")
                .expect("a suspend lambda's generated parameter role has a JVM name"),
            role => panic!("a suspend lambda's {member:?} declares no {role:?} parameter"),
        })
        .collect()
}

pub(super) fn value_class_equals_operand(ordinal: u8) -> &'static str {
    match ordinal {
        1 => "p1",
        2 => "p2",
        _ => panic!("a value-class equality operand is first or second"),
    }
}

/// The realized SAM-converted lambda class and target for `function` when its SAM method takes an
/// extension receiver.
fn sam_extension_lambda(
    ir: &IrFile,
    function: u32,
) -> Option<(&krusty::ir::IrLambdaClass, &krusty::ir::IrSamTarget)> {
    ir.classes.iter().find_map(|class| {
        let lambda = class.lambda.as_ref()?;
        (lambda.invoke == function)
            .then_some((lambda, lambda.sam.as_deref()?))
            .filter(|(_, target)| target.has_receiver)
    })
}

/// kotlinc's spelling of a SAM interface method's extension receiver: `$this$<method>`, with any
/// value-class mangle suffix escaped when rendering the written local-variable table and stripped
/// when quoting the declared method name (`sam_names::rename` mangles `target.method` in place).
fn sam_extension_receiver_spelling(
    ir: &IrFile,
    function: u32,
    target: &krusty::ir::IrSamTarget,
    spelling: ReceiverSpelling,
) -> String {
    let method = match (spelling, ir.value_class_mangle_suffixes.get(&function)) {
        (ReceiverSpelling::Declared, Some(suffix)) => {
            target.method.strip_suffix(suffix).unwrap_or(&target.method)
        }
        _ => &target.method,
    };
    format!("$this${}", super::debug_local_names::escaped(method))
}

/// Local-variable spellings for one complete physical parameter identity list. An entry may be
/// unnamed; that absence is preserved for class-file surfaces that support `name_index = 0` and
/// omitted LVT rows.
pub(super) fn function_locals(
    ir: &IrFile,
    function: u32,
    types: &[krusty::types::Ty],
) -> Option<Vec<Option<String>>> {
    let identities = ir.function_parameter_identities(function)?;
    let anonymous = anonymous_context_local_names(ir, function, types)
        .unwrap_or_else(|| vec![None; identities.len()]);
    let sam_extension = sam_extension_lambda(ir, function).map(|(_, target)| target);
    Some(
        identities
            .iter()
            .zip(anonymous)
            .enumerate()
            .map(|(index, (identity, anonymous))| {
                anonymous.or_else(|| {
                    sam_extension
                        .filter(|target| index == target.context_count as usize)
                        .map(|target| {
                            sam_extension_receiver_spelling(
                                ir,
                                function,
                                target,
                                ReceiverSpelling::Written,
                            )
                        })
                        .or_else(|| {
                            function_local_variable(
                                ir,
                                function,
                                identity,
                                ReceiverSpelling::Written,
                            )
                        })
                })
            })
            .collect(),
    )
}

/// Local-variable spellings for the parameters of a synthetic `access$<name>` bridge forwarding to
/// `function`. The target's own table spells an extension receiver `$this$<name>`; the bridge
/// takes that receiver as an ordinary parameter and spells it `$receiver`, as kotlinc's `access$`
/// local table does, whether the bridge forwards to a member or to a static declaration.
pub(super) fn access_bridge_locals(
    ir: &IrFile,
    function: u32,
    types: &[krusty::types::Ty],
) -> Option<Vec<Option<String>>> {
    let identities = ir.function_parameter_identities(function)?;
    let names = function_locals(ir, function, types)?;
    Some(
        names
            .into_iter()
            .zip(identities)
            .map(|(name, identity)| {
                if identity.role == IrParameterRole::ExtensionReceiver {
                    Some(HOLDER_EXTENSION_RECEIVER.to_string())
                } else {
                    name
                }
            })
            .collect(),
    )
}

/// Local-variable spellings for a static property-annotation marker. Its extension receiver is the
/// property's receiver rather than a callable receiver, and kotlinc publishes that slot as
/// `<this>`; context parameters keep their ordinary declaration spellings.
pub(super) fn property_annotation_marker_locals(
    ir: &IrFile,
    function: u32,
    types: &[krusty::types::Ty],
) -> Option<Vec<Option<String>>> {
    let identities = ir.function_parameter_identities(function)?;
    let semantic_types = function_semantic_parameter_types(ir, function, identities, types);
    let anonymous = disambiguated_anonymous_context_labels(identities, &semantic_types);
    Some(
        identities
            .iter()
            .zip(anonymous)
            .map(|(identity, anonymous)| {
                if identity.role == IrParameterRole::ExtensionReceiver {
                    Some("<this>".to_string())
                } else {
                    anonymous.or_else(|| local_variable(identity, ""))
                }
            })
            .collect(),
    )
}

/// Context parameter labels are declaration-derived and shared by emitted and inlined methods.
pub(super) fn anonymous_context_local_names(
    ir: &IrFile,
    function: u32,
    types: &[krusty::types::Ty],
) -> Option<Vec<Option<String>>> {
    if ir
        .reference
        .has(krusty::kotlin_version::Quirk::LambdaContextParametersOmittedFromLocals)
        && ir
            .lambda_origins
            .get(&function)
            .is_some_and(|origin| origin.form == IrLambdaForm::Literal)
    {
        return None;
    }
    let identities = ir.function_parameter_identities(function)?;
    if !identities.iter().any(|identity| {
        matches!(
            identity.role,
            IrParameterRole::AnonymousContextParameter { .. }
        )
    }) {
        return None;
    }
    let semantic_types = function_semantic_parameter_types(ir, function, identities, types);
    Some(disambiguated_anonymous_context_labels(
        identities,
        &semantic_types,
    ))
}

/// kotlinc's spelling of the extension receiver of a value class's interface entry. The entry is a
/// fresh member on the box under its own JVM name (`f-<hash>`, `getC`) that keeps its receiver as
/// an extension receiver, so the receiver is labeled after that name with its non-identifier
/// characters escaped (`$this$f_u2d<hash>`), never after the source declaration or its property.
/// Its local-variable row and its `MethodParameters` name agree.
pub(super) fn value_class_interface_entry_receiver(entry_name: &str) -> String {
    format!("$this${}", crate::debug_local_names::escaped(entry_name))
}

/// kotlinc's spelling of a source lambda's extension receiver: `$this$<label>` after the lambda's
/// label, and `<this>` for a lambda without one.
pub(super) fn lambda_receiver(origin: &krusty::ir::IrLambdaOrigin) -> String {
    match origin.label.as_deref() {
        Some(label) => format!("$this${}", super::debug_local_names::escaped(label)),
        None => "<this>".to_string(),
    }
}

/// Which of kotlinc's two spellings of a source extension receiver a surface takes.
#[derive(Clone, Copy)]
enum ReceiverSpelling {
    /// The replacement parameter inline-class lowering declares, named before the function is
    /// renamed: the null-check guard and the parameter's own name quote it (`$this$top`).
    Declared,
    /// The local table, written from the function's final IR name (`$this$top_u2dK5cTq2M`).
    Written,
}

/// JVM local-table spelling for a parameter of one exact common-IR function, apart from the
/// anonymous context labels [`function_locals`] adds for the whole parameter list.
///
/// A source extension declaration uses kotlinc's `$this$<function>` spelling. A receiver lambda's
/// static implementation instead uses [`lambda_receiver`]'s spelling after its checked label; the
/// typed lambda edge selects that ABI surface, without making common IR encode either JVM spelling.
fn function_local_variable(
    ir: &IrFile,
    function: u32,
    identity: &IrParameterIdentity,
    spelling: ReceiverSpelling,
) -> Option<String> {
    if let Some((owner, parameter)) = identity.constructor_receiver() {
        return Some(
            super::capture_names::lifted_constructor_receiver(ir, function, owner, parameter)
                .expect("a captured constructor receiver keeps its exact original prefix"),
        );
    }
    if let IrParameterRole::CapturedReceiver { ordinal } = identity.role {
        let (name, _) = super::capture_names::lifted_receiver(ir, function, ordinal as usize)
            .expect("a lifted callable publishes the origin of each captured receiver");
        return Some(name);
    }
    if matches!(identity.role, IrParameterRole::ExtensionReceiver) {
        if let Some(lambda) = ir.classes.iter().find_map(|class| {
            class
                .lambda
                .as_ref()
                .filter(|lambda| lambda.invoke == function)
        }) {
            return Some(match lambda.extension_receiver_label.as_deref() {
                Some(label) => format!("$this${}", super::debug_local_names::escaped(label)),
                None => "<this>".to_string(),
            });
        }
        // Only a source lambda's implementation takes an extension receiver among the functions
        // with lambda parameters; a generated adapter passes its receiver as a value.
        if ir.lambda_own_params_from.contains_key(&function) {
            let origin = ir
                .lambda_origins
                .get(&function)
                .expect("a lambda's extension receiver belongs to a source lambda");
            return Some(lambda_receiver(origin));
        }
        // kotlinc names the receiver after the function's IR name when it writes the method. A
        // local function has its lifted name by then (`top$wrap`), mangled for a JVM local.
        if let Some(lifted) = ir.lifted_names.get(&function) {
            return Some(format!(
                "$this${}",
                super::debug_local_names::escaped(lifted)
            ));
        }
        return Some(match value_class_mangled_name(ir, function, spelling) {
            // By then kotlinc's inline-class lowering has renamed a function with a value class in
            // its signature to its `-<hash>` mangle, which the receiver's name escapes.
            Some(ir_name) => format!("$this${}", super::debug_local_names::escaped(&ir_name)),
            None => format!("$this${}", extension_source_name(ir, function)),
        });
    }
    // kotlinc's `LocalDeclarationsLowering` keeps a captured variable's own name when a named
    // local function or an anonymous function captures it (a shared cell included), and
    // `$`-prefixes a captured parameter and whatever a lambda literal captures.
    if let (Some(name), IrParameterRole::CapturedValue { capture, .. }) =
        (&identity.source_name, identity.role)
    {
        if capture.declaration == IrCapturedDeclaration::Variable
            && capture.capturer != IrCapturingCallable::Lambda
        {
            return Some(name.clone());
        }
    }
    local_variable(identity, "")
}

fn extension_source_name(ir: &IrFile, function: u32) -> &str {
    ir.facts(function)
        .source_name
        .as_ref()
        .expect("an extension receiver retains its declaration source name")
}

/// The `-<hash>` name kotlinc's inline-class lowering gives a function with a value class in its
/// signature, when the written spelling is asked for.
fn value_class_mangled_name(
    ir: &IrFile,
    function: u32,
    spelling: ReceiverSpelling,
) -> Option<String> {
    ir.value_class_mangle_suffixes
        .get(&function)
        .filter(|_| matches!(spelling, ReceiverSpelling::Written))
        .map(|suffix| format!("{}{suffix}", extension_source_name(ir, function)))
}

/// Local-variable spellings for the parameters of an inline function's `$default` stub, whose
/// copied body kotlinc describes with the stub's own parameters. A member's stub is static and
/// takes the extension receiver as its `$receiver` value; a top-level stub keeps an extension
/// receiver, named after the stub (`$this$f_u24default`). The dispatch receiver is the caller's.
pub(super) fn default_stub_locals(
    ir: &IrFile,
    function: u32,
    types: &[krusty::types::Ty],
    member_stub: bool,
) -> Option<Vec<Option<String>>> {
    let identities = ir.function_parameter_identities(function)?;
    let mut locals = function_locals(ir, function, types)?;
    for (local, identity) in locals.iter_mut().zip(identities) {
        if identity.role != IrParameterRole::ExtensionReceiver {
            continue;
        }
        *local = Some(if member_stub {
            "$receiver".to_string()
        } else {
            let function_name = value_class_mangled_name(ir, function, ReceiverSpelling::Written)
                .unwrap_or_else(|| extension_source_name(ir, function).to_string());
            format!(
                "$this${}",
                super::debug_local_names::escaped(&format!("{function_name}$default"))
            )
        });
    }
    Some(locals)
}

/// Name of one Java-reflection `MethodParameters` entry.
pub(super) fn method_parameter(
    identity: &IrParameterIdentity,
    function_name: &str,
) -> Option<String> {
    local_variable(identity, function_name)
}

fn disambiguated_anonymous_context_labels(
    identities: &[IrParameterIdentity],
    types: &[krusty::types::Ty],
) -> Vec<Option<String>> {
    assert_eq!(identities.len(), types.len());
    anonymous_context_labels::disambiguated(
        identities
            .iter()
            .zip(types)
            .map(|(identity, ty)| {
                matches!(
                    identity.role,
                    IrParameterRole::AnonymousContextParameter { .. }
                )
                .then_some(*ty)
            })
            .collect(),
    )
}

fn function_semantic_parameter_types(
    ir: &IrFile,
    function: u32,
    identities: &[IrParameterIdentity],
    physical_types: &[krusty::types::Ty],
) -> Vec<krusty::types::Ty> {
    let before_lowering = ir
        .vc_declared_sigs
        .get(&function)
        .map(|(_, params, _)| params.as_slice())
        .or_else(|| {
            ir.suspend_declared_sigs
                .get(&function)
                .map(|(params, _)| params.as_slice())
        });
    let source = ir
        .signatures
        .get(&function)
        .map(|signature| signature.params.as_slice())
        .or_else(|| {
            ir.member_semantic_sigs
                .get(&function)
                .map(|(params, _)| params.as_slice())
        });
    // A lifted callable's saved pre-lowering signature includes its leading captures. The
    // context ordinal is relative to the declaration's own inputs, as in a source signature.
    let capture_prefix = identities
        .iter()
        .take_while(|identity| {
            matches!(
                identity.role,
                IrParameterRole::CapturedValue { .. } | IrParameterRole::CapturedReceiver { .. }
            )
        })
        .count();
    let declared = before_lowering
        .map(|params| (params, capture_prefix))
        .or_else(|| source.map(|params| (params, 0)));
    identities
        .iter()
        .enumerate()
        .map(|(index, identity)| match identity.role {
            IrParameterRole::AnonymousContextParameter { ordinal } => match declared {
                Some((params, prefix)) => *params
                    .get(prefix + ordinal as usize)
                    .expect("an anonymous context parameter retains its declared semantic type"),
                // These maps are installed only when a representation pass changes a declaration
                // parameter. Without one, the function's physical list is still the checked common-
                // IR semantic list; there is no second spelling or descriptor path to consult.
                None => physical_types[index],
            },
            _ => physical_types[index],
        })
        .collect()
}

/// The identities of a constructor's physical parameters: the one projection its
/// `LocalVariableTable` and `MethodParameters` names and flags are derived from.
pub(super) fn constructor_identities(
    arguments: &[krusty::ir::IrCtorArg],
) -> Vec<IrParameterIdentity> {
    let mut context_ordinal = 0u32;
    arguments
        .iter()
        .enumerate()
        .map(|(physical_ordinal, argument)| {
            if let krusty::ir::IrCtorParameterProvenance::ScriptReceiver { ordinal } =
                argument.provenance
            {
                return IrParameterIdentity::generated(
                    IrGeneratedParameterRole::ScriptReceiver { ordinal },
                    None,
                );
            }
            let identity = match argument.context_kind {
                krusty::types::ContextParameterKind::Named => IrParameterIdentity::context_value(
                    argument
                        .name
                        .as_deref()
                        .expect("a named classifier context parameter retains its source name"),
                ),
                krusty::types::ContextParameterKind::Anonymous => {
                    IrParameterIdentity::anonymous_context_parameter(context_ordinal)
                }
                krusty::types::ContextParameterKind::LegacyReceiver => {
                    IrParameterIdentity::context_receiver(context_ordinal)
                }
                krusty::types::ContextParameterKind::None
                    if argument.provenance
                        == krusty::ir::IrCtorParameterProvenance::ContinuationDispatchReceiver =>
                {
                    IrParameterIdentity::generated(
                        IrGeneratedParameterRole::ContinuationDispatchReceiver,
                        None,
                    )
                }
                krusty::types::ContextParameterKind::None
                    if argument.provenance
                        == krusty::ir::IrCtorParameterProvenance::Continuation =>
                {
                    IrParameterIdentity::generated(IrGeneratedParameterRole::Continuation, None)
                }
                krusty::types::ContextParameterKind::None
                    if argument.provenance
                        == krusty::ir::IrCtorParameterProvenance::EnclosingInstance =>
                {
                    assert!(
                        argument.name.is_none() && argument.capture.is_none(),
                        "a generated constructor parameter has no source or capture identity"
                    );
                    assert_eq!(
                        physical_ordinal, 0,
                        "an outer instance is its constructor's first parameter"
                    );
                    IrParameterIdentity::generated(IrGeneratedParameterRole::OuterInstance, None)
                }
                krusty::types::ContextParameterKind::None => match argument.name.as_deref() {
                    Some(name) => IrParameterIdentity::source(name),
                    None => IrParameterIdentity::generated(
                        IrGeneratedParameterRole::Positional {
                            ordinal: physical_ordinal as u32,
                        },
                        None,
                    ),
                },
            };
            if argument.context_kind != krusty::types::ContextParameterKind::None {
                context_ordinal += 1;
            }
            identity
        })
        .collect()
}

fn constructor_anonymous_labels(
    arguments: &[krusty::ir::IrCtorArg],
    identities: &[IrParameterIdentity],
) -> Vec<Option<String>> {
    let semantic_types = arguments
        .iter()
        .map(|argument| argument.declared_ty.unwrap_or(argument.ty))
        .collect::<Vec<_>>();
    disambiguated_anonymous_context_labels(identities, &semantic_types)
}

pub(super) fn constructor_method_parameters(
    arguments: &[krusty::ir::IrCtorArg],
) -> Vec<Option<String>> {
    let identities = constructor_identities(arguments);
    let anonymous = constructor_anonymous_labels(arguments, &identities);
    identities
        .iter()
        .enumerate()
        .map(|(index, identity)| {
            anonymous[index]
                .clone()
                .or_else(|| method_parameter(identity, "<init>"))
        })
        .collect()
}

/// A primary constructor's LocalVariableTable names. kotlinc names a local or anonymous class's
/// captured-value parameter like the field it stores into, and a captured receiver as
/// [`super::capture_names::class_captures`] says.
pub(super) fn constructor_local_variables(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
) -> Vec<Option<String>> {
    let arguments = &class.ctor_args;
    let identities = constructor_identities(arguments);
    let anonymous = constructor_anonymous_labels(arguments, &identities);
    identities
        .iter()
        .zip(anonymous)
        .zip(arguments)
        .zip(super::capture_names::class_captures(ir, class))
        .map(|(((identity, anonymous), argument), capture)| {
            // A capture lifted from an inlined lambda is stored, and kotlinc leaves it out of the
            // constructor's local-variable table. The slot still advances for the parameters after it.
            if argument
                .capture
                .as_ref()
                .is_some_and(|capture| capture.inlined)
            {
                return None;
            }
            capture
                .map(|capture| capture.parameter)
                .or(anonymous)
                .or_else(|| local_variable(identity, "<init>"))
                .or_else(|| {
                    argument
                        .anonymous_super_forward
                        .map(|ordinal| format!("$super_call_param${ordinal}"))
                })
        })
        .collect()
}

pub(super) fn constructor_assertions(arguments: &[krusty::ir::IrCtorArg]) -> Vec<Option<String>> {
    let identities = constructor_identities(arguments);
    let anonymous = constructor_anonymous_labels(arguments, &identities);
    identities
        .iter()
        .enumerate()
        .map(|(index, identity)| anonymous[index].clone().or_else(|| assertion(identity)))
        .collect()
}

pub(super) fn function_method_parameters(
    ir: &IrFile,
    function: u32,
    types: &[krusty::types::Ty],
) -> Option<Vec<Option<String>>> {
    let identities = ir.function_parameter_identities(function)?;
    let semantic_types = function_semantic_parameter_types(ir, function, identities, types);
    let anonymous = disambiguated_anonymous_context_labels(identities, &semantic_types);
    let sam_reference_extension = sam_extension_lambda(ir, function)
        .filter(|(lambda, _)| lambda.sam_reference)
        .map(|(_, target)| target);
    Some(
        identities
            .iter()
            .enumerate()
            .map(|(index, identity)| {
                anonymous[index].clone().or_else(|| {
                    if let Some(target) = sam_reference_extension
                        .filter(|target| index == target.context_count as usize)
                    {
                        return Some(sam_extension_receiver_spelling(
                            ir,
                            function,
                            target,
                            ReceiverSpelling::Declared,
                        ));
                    }
                    match identity.role {
                        IrParameterRole::UnusedValue => metadata(identity).map(str::to_owned),
                        _ => function_local_variable(
                            ir,
                            function,
                            identity,
                            ReceiverSpelling::Declared,
                        ),
                    }
                })
            })
            .collect(),
    )
}

pub(super) fn function_assertions(
    ir: &IrFile,
    function: u32,
    types: &[krusty::types::Ty],
) -> Option<Vec<Option<String>>> {
    let identities = ir.function_parameter_identities(function)?;
    let semantic_types = function_semantic_parameter_types(ir, function, identities, types);
    let anonymous = disambiguated_anonymous_context_labels(identities, &semantic_types);
    // kotlinc replaces a function whose signature the value-class ABI mangles (or moves to a static
    // `-impl`) with a copy whose extension receiver is an ordinary parameter, named as the
    // receiver's local variable. Its guard then quotes that name rather than `<this>`. A lambda's
    // implementation takes its receiver as such a parameter too (`$this$<label>`).
    // A function `@JvmName` renames keeps that name, but kotlinc mangles it before writing it.
    let mangled = ir.value_class_mangle_suffixes.contains_key(&function)
        || ir
            .vc_declared_sigs
            .get(&function)
            .zip(ir.functions.get(function as usize))
            .is_some_and(|((declared, ..), physical)| *declared != physical.name);
    let sam_mangled_extension = sam_extension_lambda(ir, function)
        .filter(|(lambda, _)| {
            lambda.sam_reference && ir.value_class_mangle_suffixes.contains_key(&function)
        })
        .map(|(_, target)| target);
    let replaced = ir.lambda_own_params_from.contains_key(&function)
        || is_lambda_class_invoke(ir, function)
        || mangled;
    Some(
        identities
            .iter()
            .enumerate()
            .map(|(index, identity)| {
                anonymous[index].clone().or_else(|| {
                    if let Some(target) = sam_mangled_extension
                        .filter(|target| index == target.context_count as usize)
                    {
                        return Some(sam_extension_receiver_spelling(
                            ir,
                            function,
                            target,
                            ReceiverSpelling::Declared,
                        ));
                    }
                    match identity.role {
                        IrParameterRole::ExtensionReceiver if replaced => function_local_variable(
                            ir,
                            function,
                            identity,
                            ReceiverSpelling::Declared,
                        ),
                        // A lambda's guard quotes its receiver's local name, `$this$<label>`.
                        IrParameterRole::ExtensionReceiver => ir
                            .lambda_origins
                            .get(&function)
                            .map(lambda_receiver)
                            .or_else(|| assertion(identity)),
                        _ => assertion(identity),
                    }
                })
            })
            .collect(),
    )
}

/// Whether `function` is the `invoke` of a realized lambda class, whose receiver keeps the
/// lambda's local name.
fn is_lambda_class_invoke(ir: &IrFile, function: u32) -> bool {
    ir.classes.iter().any(|class| {
        class
            .lambda
            .as_ref()
            .is_some_and(|lambda| lambda.invoke == function)
    })
}

/// kotlinc's name for an extension receiver that a static receives as an ordinary parameter: one
/// taking the interface instance first (`DefaultImpls`, `access$<name>$jd`), or a synthetic
/// `access$<name>` bridge.
const HOLDER_EXTENSION_RECEIVER: &str = "$receiver";

/// One surface's spellings of `function`'s parameters where its body is emitted. kotlinc writes a
/// static that takes a member's dispatch receiver first — an interface member's body on
/// `DefaultImpls` (`holder_receiver`) or `access$<name>$jd`, a suspend member's body moved to
/// `<name>$suspendImpl` (a recorded holder receiver) — with the interface or class instance as
/// `$this` and the extension receiver moved into an ordinary parameter named `$receiver`, which its
/// local-variable row, null check and reflection name all read. Elsewhere `names` stand.
pub(super) fn placed(
    ir: &IrFile,
    function: u32,
    holder_receiver: Option<krusty::types::TypeName>,
    names: Option<Vec<Option<String>>>,
) -> Option<Vec<Option<String>>> {
    let mut names = names?;
    if !takes_dispatch_receiver_first(ir, function, holder_receiver) {
        return Some(names);
    }
    let identities = ir
        .function_parameter_identities(function)
        .expect("parameter spellings are projected from recorded parameter identities");
    assert_eq!(
        identities.len(),
        names.len(),
        "one spelling per recorded parameter identity"
    );
    for (name, identity) in names.iter_mut().zip(identities) {
        if identity.role == IrParameterRole::ExtensionReceiver {
            *name = Some(HOLDER_EXTENSION_RECEIVER.to_string());
        }
    }
    Some(names)
}

/// Whether `function` is emitted as a static taking its member's dispatch receiver as `$this`:
/// written onto an interface's holder, or recorded with a holder receiver of its own.
pub(super) fn takes_dispatch_receiver_first(
    ir: &IrFile,
    function: u32,
    holder_receiver: Option<krusty::types::TypeName>,
) -> bool {
    holder_receiver.is_some()
        || ir
            .function_parameter_identities(function)
            .and_then(<[IrParameterIdentity]>::first)
            .is_some_and(|identity| {
                identity.role
                    == IrParameterRole::Generated(IrGeneratedParameterRole::HolderReceiver)
            })
}

/// [`placed`] for a provider-published parameter list republished on a `DefaultImpls` holder.
pub(super) fn resolved_on_holder(
    identities: &[krusty::fir::ResolvedParameterIdentity],
    names: &mut [Option<String>],
) {
    assert_eq!(
        identities.len(),
        names.len(),
        "one spelling per provider-published parameter identity"
    );
    for (name, identity) in names.iter_mut().zip(identities) {
        if matches!(
            identity,
            krusty::fir::ResolvedParameterIdentity::ExtensionReceiver
        ) {
            *name = Some(HOLDER_EXTENSION_RECEIVER.to_string());
        }
    }
}

/// Text passed to `Intrinsics.checkNotNullParameter` for one checked parameter.
pub(super) fn assertion(identity: &IrParameterIdentity) -> Option<String> {
    match identity.role {
        IrParameterRole::ExtensionReceiver => Some("<this>".to_string()),
        IrParameterRole::UnusedValue | IrParameterRole::DestructuredValue => {
            metadata(identity).map(str::to_owned)
        }
        _ => local_variable(identity, ""),
    }
}

/// Parameter identity written to coroutine `@DebugMetadata`.
pub(super) fn debug_metadata(
    identity: &IrParameterIdentity,
    function_name: &str,
) -> Option<String> {
    local_variable(identity, function_name)
}

/// Debug name for an override/bridge parameter published before common IR is built.
pub(super) fn resolved_local_variable(
    identity: &krusty::fir::ResolvedParameterIdentity,
    function_name: &str,
) -> Option<String> {
    match identity {
        krusty::fir::ResolvedParameterIdentity::Source(name)
        | krusty::fir::ResolvedParameterIdentity::ProducerValue(name) => Some(name.to_string()),
        krusty::fir::ResolvedParameterIdentity::Unnamed { .. } => None,
        krusty::fir::ResolvedParameterIdentity::InterfaceDelegationValue { ordinal } => {
            Some(format!("p{ordinal}"))
        }
        krusty::fir::ResolvedParameterIdentity::ContextValue { source_name, .. } => {
            Some(source_name.to_string())
        }
        krusty::fir::ResolvedParameterIdentity::AnonymousContextParameter { .. } => None,
        krusty::fir::ResolvedParameterIdentity::LegacyContextReceiver { ordinal } => {
            Some(format!("$context_receiver_{ordinal}"))
        }
        krusty::fir::ResolvedParameterIdentity::ExtensionReceiver => {
            Some(format!("$this${function_name}"))
        }
        krusty::fir::ResolvedParameterIdentity::PropertySetterValue => Some("<set-?>".to_string()),
        krusty::fir::ResolvedParameterIdentity::SuspendCompletion => {
            Some("$completion".to_string())
        }
    }
}

/// Local-variable spellings of a bridge. A named overridden parameter keeps that declaration's
/// spelling. An unnamed parameter — a Java binary declaration publishes none — is kotlinc's
/// positional `pN` in this table only. An anonymous context parameter on a same-module
/// overridden declaration takes `$context-<Type>`, while an external metadata-loaded declaration
/// keeps `<unused var>` as kotlinc's lazy metadata deserializer and `BridgeLowering` emit it.
pub(super) fn bridge_local_variables(
    identities: &[krusty::fir::ResolvedParameterIdentity],
    semantic_types: &[krusty::types::Ty],
    function_name: &str,
    overridden_is_external: bool,
) -> Vec<Option<String>> {
    if overridden_is_external {
        assert_eq!(
            identities.len(),
            semantic_types.len(),
            "one semantic type per provider-published parameter identity"
        );
        return identities
            .iter()
            .map(|identity| match identity {
                krusty::fir::ResolvedParameterIdentity::AnonymousContextParameter { .. } => {
                    Some("<unused var>".to_string())
                }
                krusty::fir::ResolvedParameterIdentity::Unnamed { ordinal } => {
                    Some(format!("p{ordinal}"))
                }
                _ => resolved_local_variable(identity, function_name),
            })
            .collect();
    }
    resolved_local_variables(identities, semantic_types, function_name)
        .into_iter()
        .zip(identities)
        .map(|(name, identity)| {
            name.or_else(|| match identity {
                krusty::fir::ResolvedParameterIdentity::Unnamed { ordinal } => {
                    Some(format!("p{ordinal}"))
                }
                _ => None,
            })
        })
        .collect()
}

/// Local-variable spellings for a provider-published parameter list. Anonymous context labels are
/// derived from the declaration's semantic types, never from erased bridge descriptors.
pub(super) fn resolved_local_variables(
    identities: &[krusty::fir::ResolvedParameterIdentity],
    semantic_types: &[krusty::types::Ty],
    function_name: &str,
) -> Vec<Option<String>> {
    assert_eq!(
        identities.len(),
        semantic_types.len(),
        "one semantic type per provider-published parameter identity"
    );
    let anonymous = resolved_anonymous_context_labels(identities, semantic_types);
    identities
        .iter()
        .zip(anonymous)
        .map(|(identity, anonymous)| {
            anonymous.or_else(|| resolved_local_variable(identity, function_name))
        })
        .collect()
}

/// Local-variable spellings for a synthetic accessor to one dependency declaration. Source and
/// context identities keep their declaration spelling. An unnamed Java parameter takes its
/// provider-published ordinal (`p0`, ...), and an extension receiver uses the accessor convention
/// rather than the target method's `$this$<name>` spelling.
pub(super) fn dependency_access_bridge_local_variables(
    identities: &[krusty::fir::ResolvedParameterIdentity],
    semantic_types: &[krusty::types::Ty],
    physical_types: &[krusty::types::Ty],
    physical_plan: Option<&[krusty::libraries::PhysicalParameterSlot]>,
    function_name: &str,
) -> Vec<Option<String>> {
    let source = resolved_local_variables(identities, semantic_types, function_name)
        .into_iter()
        .zip(identities)
        .map(|(name, identity)| match identity {
            krusty::fir::ResolvedParameterIdentity::Unnamed { ordinal } => {
                Some(format!("p{ordinal}"))
            }
            krusty::fir::ResolvedParameterIdentity::ExtensionReceiver => {
                Some("$receiver".to_string())
            }
            _ => name,
        })
        .collect::<Vec<_>>();
    let physical_plan = physical_plan
        .expect("a protected dependency accessor target carries a physical parameter plan");
    assert_eq!(
        physical_plan.len(),
        physical_types.len(),
        "a protected dependency accessor target names every physical parameter slot"
    );
    physical_plan
        .iter()
        .map(|slot| match *slot {
            krusty::libraries::PhysicalParameterSlot::Source(ordinal) => source
                .get(ordinal as usize)
                .cloned()
                .expect("a physical source slot names an existing semantic parameter"),
            krusty::libraries::PhysicalParameterSlot::Continuation => {
                Some("$completion".to_string())
            }
            krusty::libraries::PhysicalParameterSlot::Dispatch => {
                panic!("a virtual protected dependency target cannot carry a dispatch ABI slot")
            }
        })
        .collect()
}

/// Kotlin's generated local name for a specialized inherited-collection delegate parameter.
///
/// The bridge plan supplies the metadata declaration's complete arity and records this generated
/// identity before emission; classfile emission never recovers it from a descriptor.
pub(super) fn inherited_collection_specialized_local(ordinal: usize) -> String {
    format!("p{ordinal}")
}

/// The name kotlinc's Java class reader gives a parameter of a Java method compiled without
/// parameter names (a JDK interface's default member): `p` and its ordinal.
pub(super) fn unnamed_java_parameter(ordinal: usize) -> String {
    format!("p{ordinal}")
}

fn resolved_anonymous_context_labels(
    identities: &[krusty::fir::ResolvedParameterIdentity],
    semantic_types: &[krusty::types::Ty],
) -> Vec<Option<String>> {
    assert_eq!(identities.len(), semantic_types.len());
    let projected = identities
        .iter()
        .map(|identity| match identity {
            krusty::fir::ResolvedParameterIdentity::AnonymousContextParameter { ordinal } => {
                IrParameterIdentity::anonymous_context_parameter(*ordinal)
            }
            _ => IrParameterIdentity::generated(
                IrGeneratedParameterRole::Positional { ordinal: 0 },
                None,
            ),
        })
        .collect::<Vec<_>>();
    disambiguated_anonymous_context_labels(&projected, semantic_types)
}

pub(super) fn resolved_method_parameters(
    identities: &[krusty::fir::ResolvedParameterIdentity],
    semantic_types: &[krusty::types::Ty],
    function_name: &str,
) -> Vec<Option<String>> {
    let anonymous = resolved_anonymous_context_labels(identities, semantic_types);
    identities
        .iter()
        .enumerate()
        .map(|(index, identity)| {
            anonymous[index]
                .clone()
                .or_else(|| resolved_local_variable(identity, function_name))
        })
        .collect()
}

pub(super) fn resolved_assertions(
    identities: &[krusty::fir::ResolvedParameterIdentity],
    semantic_types: &[krusty::types::Ty],
    function_name: &str,
) -> Vec<Option<String>> {
    let anonymous = resolved_anonymous_context_labels(identities, semantic_types);
    identities
        .iter()
        .enumerate()
        .map(|(index, identity)| {
            anonymous[index].clone().or_else(|| match identity {
                krusty::fir::ResolvedParameterIdentity::ExtensionReceiver => {
                    Some("<this>".to_string())
                }
                _ => resolved_local_variable(identity, function_name),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{
        FnParamInfo, IrFunction, IrGeneratedParameterRole, IrParameterCheck, IrParameterIdentity,
    };

    #[test]
    fn each_jvm_surface_projects_the_receiver_for_its_own_contract() {
        let receiver = IrParameterIdentity::extension_receiver();
        assert_eq!(
            local_variable(&receiver, "inspect"),
            Some("$this$inspect".to_string())
        );
        assert_eq!(assertion(&receiver), Some("<this>".to_string()));
        assert_eq!(metadata(&receiver), None);
    }

    #[test]
    fn a_lambda_parameter_with_a_special_name_has_no_local_variable_row() {
        for (role, name) in [
            (IrParameterRole::UnusedValue, "<unused var>"),
            (IrParameterRole::DestructuredValue, "<destruct>"),
        ] {
            let parameter = IrParameterIdentity {
                source_name: None,
                role,
                provenance: krusty::ir::IrParameterProvenance::SourceDeclared,
            };
            assert_eq!(local_variable(&parameter, "box$lambda$0"), None);
            assert_eq!(metadata(&parameter), Some(name));
            assert_eq!(assertion(&parameter), Some(name.to_string()));
        }
    }

    #[test]
    fn a_lambda_literal_quotes_its_context_parameter_and_names_its_local_from_2_5() {
        let receiver = krusty::types::Ty::obj("Receiver");
        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "functionType$lambda$0".to_string(),
            params: vec![receiver],
            ret: krusty::types::Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        ir.facts_mut(function).params = Some(FnParamInfo::identities(vec![
            IrParameterIdentity::anonymous_context_parameter(0),
        ]));
        ir.lambda_origins.insert(
            function,
            krusty::ir::IrLambdaOrigin {
                identity: 0,
                lexical_owner: None,
                enclosing_name: "functionType".into(),
                binding_name: None,
                ordinal: 0,
                implementation_name: "functionType".into(),
                implementation_ordinal: 0,
                receiver_parameter: None,
                label: None,
                form: IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );
        use krusty::kotlin_version::{KotlinVersion, ReferenceProfile};
        let label = Some("$context-Receiver".to_string());
        for (release, local) in [
            (KotlinVersion::V2_4_21, None),
            (KotlinVersion::V2_5_0, label.clone()),
        ] {
            ir.reference = ReferenceProfile::of_release(release);
            assert_eq!(
                function_locals(&ir, function, &[receiver]),
                Some(vec![local])
            );
            assert_eq!(
                function_assertions(&ir, function, &[receiver]),
                Some(vec![label.clone()])
            );
        }

        let mut declared = IrFile::default();
        let declared_function = declared.add_fun(IrFunction {
            name: "anonymous".to_string(),
            params: vec![receiver],
            ret: krusty::types::Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        declared.facts_mut(declared_function).params = Some(FnParamInfo::identities(vec![
            IrParameterIdentity::anonymous_context_parameter(0),
        ]));
        let declared_local = Some("$context-Receiver".to_string());
        assert_eq!(
            function_locals(&declared, declared_function, &[receiver]),
            Some(vec![declared_local])
        );
    }

    #[test]
    fn a_local_delegate_storage_parameter_keeps_kotlincs_dollar_prefix() {
        let storage = IrParameterIdentity::generated(
            IrGeneratedParameterRole::LocalDelegateStorage,
            Some("delegated$delegate".to_string()),
        );
        assert_eq!(
            local_variable(&storage, "one$lambda$0$0"),
            Some("$delegated$delegate".to_string())
        );
        assert_eq!(
            method_parameter(&storage, "one$lambda$0$0"),
            Some("$delegated$delegate".to_string())
        );
        assert_eq!(metadata(&storage), Some("delegated$delegate"));
        let dispatch =
            IrParameterIdentity::generated(IrGeneratedParameterRole::LocalDelegateDispatch, None);
        assert_eq!(
            local_variable(&dispatch, "read$lambda$0"),
            Some("this$0".to_string())
        );
    }

    #[test]
    fn an_unnamed_generated_parameter_never_acquires_a_positional_name() {
        let generated = IrParameterIdentity::generated(
            IrGeneratedParameterRole::Positional { ordinal: 3 },
            None,
        );
        assert_eq!(local_variable(&generated, "inspect"), None);
        assert_eq!(method_parameter(&generated, "inspect"), None);
        assert_eq!(metadata(&generated), None);
    }

    #[test]
    fn interface_delegation_parameter_is_formatted_only_at_the_jvm_boundary() {
        let generated = IrParameterIdentity::generated(
            IrGeneratedParameterRole::InterfaceDelegationValue { ordinal: 2 },
            None,
        );
        assert_eq!(generated.source_name, None);
        assert_eq!(
            local_variable(&generated, "forward"),
            Some("p2".to_string())
        );
        assert_eq!(
            method_parameter(&generated, "forward"),
            Some("p2".to_string())
        );
        assert_eq!(metadata(&generated), None);
    }

    #[test]
    fn receiver_lambda_uses_its_backend_debug_surface() {
        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "transform$lambda$0".to_string(),
            params: vec![krusty::types::Ty::String],
            ret: krusty::types::Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        ir.facts_mut(function).params = Some(FnParamInfo::identities(vec![
            IrParameterIdentity::extension_receiver(),
        ]));
        ir.lambda_own_params_from.insert(function, 0);
        let origin = |label: Option<&str>| krusty::ir::IrLambdaOrigin {
            identity: 0,
            lexical_owner: None,
            enclosing_name: "transform".into(),
            binding_name: None,
            ordinal: 0,
            implementation_name: "transform".into(),
            implementation_ordinal: 0,
            receiver_parameter: Some(0),
            label: label.map(str::to_owned),
            form: krusty::ir::IrLambdaForm::Literal,
            explicit_suspend: false,
            restricted_receiver: false,
            result_spelling: Default::default(),
            class_provenance: None,
            deep_copy: false,
        };

        ir.lambda_origins.insert(function, origin(None));
        assert_eq!(
            function_locals(&ir, function, &[krusty::types::Ty::String]),
            Some(vec![Some("<this>".to_string())])
        );
        ir.lambda_origins.insert(function, origin(Some("build")));
        assert_eq!(
            function_locals(&ir, function, &[krusty::types::Ty::String]),
            Some(vec![Some("$this$build".to_string())])
        );
    }

    #[test]
    #[should_panic(expected = "a lambda's extension receiver belongs to a source lambda")]
    fn a_lambda_receiver_without_a_source_lambda_is_rejected() {
        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "adapter".to_string(),
            params: vec![krusty::types::Ty::String],
            ret: krusty::types::Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        ir.facts_mut(function).params = Some(FnParamInfo::identities(vec![
            IrParameterIdentity::extension_receiver(),
        ]));
        ir.lambda_own_params_from.insert(function, 0);

        let _ = function_locals(&ir, function, &[krusty::types::Ty::String]);
    }

    #[test]
    fn declared_extension_receiver_uses_only_its_published_source_name() {
        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "renamed-physical".to_string(),
            params: vec![krusty::types::Ty::String],
            ret: krusty::types::Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        ir.facts_mut(function).params = Some(FnParamInfo::identities(vec![
            IrParameterIdentity::extension_receiver(),
        ]));
        ir.facts_mut(function).source_name = Some("transform".to_string());

        assert_eq!(
            function_locals(&ir, function, &[krusty::types::Ty::String]),
            Some(vec![Some("$this$transform".to_string())])
        );
    }

    #[test]
    #[should_panic(expected = "an extension receiver retains its declaration source name")]
    fn declared_extension_receiver_never_uses_a_physical_function_name() {
        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "renamed-physical".to_string(),
            params: vec![krusty::types::Ty::String],
            ret: krusty::types::Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        ir.facts_mut(function).params = Some(FnParamInfo::identities(vec![
            IrParameterIdentity::extension_receiver(),
        ]));

        let _ = function_locals(&ir, function, &[krusty::types::Ty::String]);
    }

    #[test]
    fn anonymous_context_label_uses_the_declared_value_class_not_its_carrier() {
        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "inspect-erased".to_string(),
            params: vec![krusty::types::Ty::String, krusty::types::Ty::String],
            ret: krusty::types::Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None::<IrParameterCheck>; 2],
        });
        ir.facts_mut(function).params = Some(FnParamInfo::identities(vec![
            IrParameterIdentity::anonymous_context_parameter(0),
            IrParameterIdentity::source("value"),
        ]));
        ir.vc_declared_sigs.insert(
            function,
            (
                "inspect".to_string(),
                vec![
                    krusty::types::Ty::obj("demo/Wrapped"),
                    krusty::types::Ty::String,
                ],
                krusty::types::Ty::Unit,
            ),
        );

        assert_eq!(
            function_method_parameters(
                &ir,
                function,
                &[krusty::types::Ty::String, krusty::types::Ty::String],
            ),
            Some(vec![
                Some("$context-Wrapped".to_string()),
                Some("value".to_string()),
            ])
        );
        assert_eq!(
            function_locals(
                &ir,
                function,
                &[krusty::types::Ty::String, krusty::types::Ty::String],
            ),
            Some(vec![
                Some("$context-Wrapped".to_string()),
                Some("value".to_string()),
            ])
        );
    }

    #[test]
    fn lifted_context_labels_skip_captures_in_saved_signatures() {
        use krusty::types::Ty;

        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "lifted".into(),
            params: vec![Ty::String, Ty::Int],
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None; 2],
        });
        let identities = [
            IrParameterIdentity::captured_receiver(0),
            IrParameterIdentity::anonymous_context_parameter(0),
        ];
        let physical = [Ty::String, Ty::Int];
        let capture = Ty::obj("demo/Capture");
        let context = Ty::obj("demo/Context");
        let declared = vec![capture, context];

        ir.vc_declared_sigs
            .insert(function, ("lifted".into(), declared.clone(), Ty::Unit));
        assert_eq!(
            function_semantic_parameter_types(&ir, function, &identities, &physical),
            vec![Ty::String, context]
        );

        ir.vc_declared_sigs.remove(&function);
        ir.suspend_declared_sigs
            .insert(function, (declared, Ty::Unit));
        assert_eq!(
            function_semantic_parameter_types(&ir, function, &identities, &physical),
            vec![Ty::String, context]
        );
    }

    #[test]
    fn dependency_bridge_names_follow_the_provider_physical_slot_plan() {
        use krusty::fir::ResolvedParameterIdentity;
        use krusty::libraries::PhysicalParameterSlot;
        use krusty::types::Ty;

        assert_eq!(
            dependency_access_bridge_local_variables(
                &[
                    ResolvedParameterIdentity::ExtensionReceiver,
                    ResolvedParameterIdentity::Source("named".into()),
                    ResolvedParameterIdentity::Unnamed { ordinal: 2 },
                ],
                &[Ty::String, Ty::Int, Ty::Long],
                &[
                    Ty::String,
                    Ty::Int,
                    Ty::Long,
                    Ty::obj("kotlin/coroutines/Continuation"),
                ],
                Some(&[
                    PhysicalParameterSlot::Source(0),
                    PhysicalParameterSlot::Source(1),
                    PhysicalParameterSlot::Source(2),
                    PhysicalParameterSlot::Continuation,
                ]),
                "renamed-physical",
            ),
            vec![
                Some("$receiver".to_string()),
                Some("named".to_string()),
                Some("p2".to_string()),
                Some("$completion".to_string()),
            ]
        );
    }

    #[test]
    fn bridge_locals_format_only_an_unnamed_identity_positionally() {
        use krusty::fir::ResolvedParameterIdentity;
        use krusty::types::Ty;

        assert_eq!(
            bridge_local_variables(
                &[
                    ResolvedParameterIdentity::Source("named".into()),
                    ResolvedParameterIdentity::Unnamed { ordinal: 1 },
                ],
                &[Ty::String, Ty::String],
                "map",
                false,
            ),
            vec![Some("named".to_string()), Some("p1".to_string())]
        );
        assert_eq!(
            bridge_local_variables(
                &[
                    ResolvedParameterIdentity::AnonymousContextParameter { ordinal: 0 },
                    ResolvedParameterIdentity::AnonymousContextParameter { ordinal: 1 },
                    ResolvedParameterIdentity::ExtensionReceiver,
                ],
                &[Ty::nullable(Ty::obj("kotlin/Any")), Ty::String, Ty::String],
                "getFoo",
                false,
            ),
            vec![
                Some("$context-Any".to_string()),
                Some("$context-String".to_string()),
                Some("$this$getFoo".to_string()),
            ]
        );
        assert_eq!(
            bridge_local_variables(
                &[
                    ResolvedParameterIdentity::AnonymousContextParameter { ordinal: 0 },
                    ResolvedParameterIdentity::AnonymousContextParameter { ordinal: 1 },
                    ResolvedParameterIdentity::ExtensionReceiver,
                ],
                &[Ty::nullable(Ty::obj("kotlin/Any")), Ty::String, Ty::String],
                "getFoo",
                true,
            ),
            vec![
                Some("<unused var>".to_string()),
                Some("<unused var>".to_string()),
                Some("$this$getFoo".to_string()),
            ]
        );
        assert_eq!(
            resolved_local_variable(&ResolvedParameterIdentity::Unnamed { ordinal: 1 }, "map"),
            None,
            "the generic provider projection remains unnamed"
        );
    }

    #[test]
    #[should_panic(expected = "one semantic type per provider-published parameter identity")]
    fn resolved_provider_parameter_names_reject_a_mismatched_semantic_arity() {
        resolved_local_variables(
            &[krusty::fir::ResolvedParameterIdentity::Source(
                "value".into(),
            )],
            &[],
            "inspect",
        );
    }

    fn sam_extension_ir(
        context_count: u32,
        sam_reference: bool,
        receiver_label: Option<&str>,
        mangle_suffix: Option<&str>,
    ) -> (IrFile, u32, Vec<krusty::types::Ty>) {
        use krusty::ir::{
            IrClass, IrGeneratedParameterRole, IrInvokeBridge, IrLambdaClass, IrLambdaForm,
            IrLambdaOrigin, IrSamMethod, IrSamPlacement, IrSamTarget,
        };
        use krusty::types::{type_name, Ty};

        let mut params = vec![Ty::Int; context_count as usize];
        let receiver_ordinal = context_count;
        params.push(Ty::String);
        params.push(Ty::String);

        let mut ir = IrFile::default();
        let function = ir.add_fun(IrFunction {
            name: "accept".to_string(),
            params: params.clone(),
            ret: Ty::String,
            body: None,
            is_static: false,
            dispatch_receiver: Some(type_name("demo/Sam$1")),
            param_checks: vec![None; params.len()],
        });

        let mut identities: Vec<_> = (0..context_count)
            .map(|ordinal| {
                IrParameterIdentity::generated(
                    IrGeneratedParameterRole::SamAdapterValue { ordinal },
                    None,
                )
            })
            .collect();
        identities.push(if sam_reference {
            IrParameterIdentity::generated(
                IrGeneratedParameterRole::SamAdapterValue {
                    ordinal: receiver_ordinal,
                },
                None,
            )
        } else {
            IrParameterIdentity::extension_receiver()
        });
        identities.push(if sam_reference {
            IrParameterIdentity::generated(
                IrGeneratedParameterRole::SamAdapterValue {
                    ordinal: receiver_ordinal + 1,
                },
                None,
            )
        } else {
            IrParameterIdentity::source("s")
        });
        ir.facts_mut(function).params = Some(FnParamInfo::identities(identities));
        if let Some(suffix) = mangle_suffix {
            ir.value_class_mangle_suffixes
                .insert(function, suffix.to_string());
        }

        let mut class = IrClass::synthetic(type_name("demo/Sam$1"));
        class.lambda = Some(IrLambdaClass {
            public_inline: false,
            public_inline_abi: false,
            inline_origin: false,
            requires_reification: false,
            extension_receiver_label: receiver_label.map(str::to_owned),
            invoke: function,
            function_type: Ty::obj("demo/ExtSam"),
            raw_supertype: false,
            captures: Vec::new(),
            shared_capture_holders: Vec::new(),
            captured_receivers: Vec::new(),
            lifting_root: None,
            lifting_scope: None,
            bridge: IrInvokeBridge::logical(params.clone(), Ty::String),
            lambda_origin: (!sam_reference).then(|| IrLambdaOrigin {
                identity: 0,
                lexical_owner: None,
                enclosing_name: "sam".into(),
                binding_name: None,
                ordinal: 0,
                implementation_name: "sam".into(),
                implementation_ordinal: 0,
                receiver_parameter: Some(receiver_ordinal),
                label: receiver_label.map(str::to_owned),
                form: IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            }),
            sam: Some(Box::new(IrSamTarget {
                classifier: type_name("demo/ExtSam"),
                method: match mangle_suffix {
                    Some(suffix) => format!("accept{suffix}"),
                    None => "accept".to_string(),
                },
                method_target: IrSamMethod::FunctionTypeInvoke,
                parameters: params.clone(),
                contravariant_parameters: vec![false; params.len()],
                result: Ty::String,
                declared_parameters: params.clone(),
                declared_result: Ty::String,
                interface_parameters: params.clone(),
                interface_result: Ty::String,
                context_count,
                has_receiver: true,
                suspend: false,
                source_suspend: false,
                requires_object_dispatch: false,
                class_realization: false,
                overridden_results: Vec::new(),
                dispatch_methods: Vec::new(),
                default_methods: Vec::new(),
                function_adapter: sam_reference,
                wraps_function_value: false,
                nullable: false,
                kotlin_interface: true,
                parameter_identities: Vec::new(),
                type_parameters: Vec::new(),
                placement: IrSamPlacement::ThisFile,
            })),
            sam_reference,
            function_delegate: None,
        });
        ir.add_generated_class(class);
        (ir, function, params)
    }

    #[test]
    fn fused_sam_reference_names_extension_receiver_across_surfaces() {
        let (ir, function, params) = sam_extension_ir(0, true, None, None);
        assert_eq!(
            function_locals(&ir, function, &params),
            Some(vec![
                Some("$this$accept".to_string()),
                Some("p1".to_string())
            ])
        );
        assert_eq!(
            function_method_parameters(&ir, function, &params),
            Some(vec![
                Some("$this$accept".to_string()),
                Some("p1".to_string())
            ])
        );
        assert_eq!(
            function_assertions(&ir, function, &params),
            Some(vec![Some("p0".to_string()), Some("p1".to_string())])
        );

        let (ctx_ir, ctx_fn, ctx_params) = sam_extension_ir(1, true, None, None);
        assert_eq!(
            function_locals(&ctx_ir, ctx_fn, &ctx_params),
            Some(vec![
                Some("p0".to_string()),
                Some("$this$accept".to_string()),
                Some("p2".to_string()),
            ])
        );
        assert_eq!(
            function_method_parameters(&ctx_ir, ctx_fn, &ctx_params),
            Some(vec![
                Some("p0".to_string()),
                Some("$this$accept".to_string()),
                Some("p2".to_string()),
            ])
        );
        assert_eq!(
            function_assertions(&ctx_ir, ctx_fn, &ctx_params),
            Some(vec![
                Some("p0".to_string()),
                Some("p1".to_string()),
                Some("p2".to_string()),
            ])
        );

        let (vc_ir, vc_fn, vc_params) = sam_extension_ir(0, true, None, Some("-u7TFFeA"));
        assert_eq!(
            function_locals(&vc_ir, vc_fn, &vc_params),
            Some(vec![
                Some("$this$accept_u2du7TFFeA".to_string()),
                Some("p1".to_string()),
            ])
        );
        assert_eq!(
            function_method_parameters(&vc_ir, vc_fn, &vc_params),
            Some(vec![
                Some("$this$accept".to_string()),
                Some("p1".to_string())
            ])
        );
        assert_eq!(
            function_assertions(&vc_ir, vc_fn, &vc_params),
            Some(vec![
                Some("$this$accept".to_string()),
                Some("p1".to_string())
            ])
        );
    }

    #[test]
    fn class_mode_sam_lambda_names_extension_receiver_across_surfaces() {
        let (ir, function, params) = sam_extension_ir(0, false, Some("ExtSam"), None);
        assert_eq!(
            function_locals(&ir, function, &params),
            Some(vec![
                Some("$this$accept".to_string()),
                Some("s".to_string())
            ])
        );
        assert_eq!(
            function_method_parameters(&ir, function, &params),
            Some(vec![
                Some("$this$ExtSam".to_string()),
                Some("s".to_string())
            ])
        );
        assert_eq!(
            function_assertions(&ir, function, &params),
            Some(vec![
                Some("$this$ExtSam".to_string()),
                Some("s".to_string())
            ])
        );

        let (vc_ir, vc_fn, vc_params) =
            sam_extension_ir(0, false, Some("ExtSam"), Some("-u7TFFeA"));
        assert_eq!(
            function_locals(&vc_ir, vc_fn, &vc_params),
            Some(vec![
                Some("$this$accept_u2du7TFFeA".to_string()),
                Some("s".to_string()),
            ])
        );
        assert_eq!(
            function_method_parameters(&vc_ir, vc_fn, &vc_params),
            Some(vec![
                Some("$this$ExtSam".to_string()),
                Some("s".to_string())
            ])
        );
        assert_eq!(
            function_assertions(&vc_ir, vc_fn, &vc_params),
            Some(vec![
                Some("$this$ExtSam".to_string()),
                Some("s".to_string())
            ])
        );
    }
}

#[cfg(test)]
mod suspend_lambda_member_tests {
    use super::suspend_lambda_member as local_variables;
    use crate::method_parameters::suspend_lambda_member as method_parameters;
    use crate::suspend::cps::{SuspendLambdaMember, SuspendLambdaParameters};
    use krusty::ir::{
        IrCapturedDeclaration, IrCapturedReceiver, IrCapturingCallable, IrFile,
        IrParameterIdentity, IrValueCapture,
    };
    use krusty::types::Ty;

    const SYNTHETIC: u16 = 0x1000;

    fn named(names: &[&str], flags: &[u16]) -> Vec<(Option<String>, u16)> {
        assert_eq!(names.len(), flags.len());
        names
            .iter()
            .zip(flags)
            .map(|(name, &flags)| (Some((*name).to_string()), flags))
            .collect()
    }

    /// A suspend lambda class's generated members are named on both class-file surfaces from the
    /// identities its realization recorded, and only from them: neither planner takes the other's
    /// rows or a descriptor position. They agree where kotlinc spells a parameter alike and differ
    /// exactly where it does not: a captured enclosing instance is `$receiver` in the
    /// constructor's local-variable table and `this$0`, its field, in `MethodParameters`.
    #[test]
    fn both_surfaces_format_the_recorded_suspend_lambda_identities() {
        let ir = IrFile::default();
        let captured = IrParameterIdentity::captured_value(
            Some("x".to_string()),
            0,
            IrValueCapture {
                declaration: IrCapturedDeclaration::Variable,
                capturer: IrCapturingCallable::Lambda,
                crossinline_parameter: None,
            },
        );
        let lambda = SuspendLambdaParameters::new(
            vec![captured, IrParameterIdentity::captured_receiver(0)],
            1,
            vec![IrCapturedReceiver::Enclosing {
                owner: None,
                classifier: krusty::types::type_name("Outer"),
            }],
            None,
        );
        let constructor = [Ty::Long, Ty::obj("Outer"), Ty::obj("Continuation")];
        assert_eq!(
            method_parameters(&ir, &lambda, SuspendLambdaMember::Constructor, &constructor),
            named(&["$x", "this$0", "$completion"], &[SYNTHETIC, SYNTHETIC, 0])
        );
        assert_eq!(
            local_variables(&ir, &lambda, SuspendLambdaMember::Constructor, &constructor),
            ["$x", "$receiver", "$completion"]
        );
        let create = [Ty::obj("Object"), Ty::obj("Continuation")];
        assert_eq!(
            method_parameters(&ir, &lambda, SuspendLambdaMember::Create, &create),
            named(&["value", "$completion"], &[0, 0])
        );
        assert_eq!(
            local_variables(&ir, &lambda, SuspendLambdaMember::Create, &create),
            ["value", "$completion"]
        );
        let invoke = [Ty::Int, Ty::obj("Continuation")];
        assert_eq!(
            method_parameters(&ir, &lambda, SuspendLambdaMember::Invoke, &invoke),
            named(&["p1", "p2"], &[0, 0])
        );
        assert_eq!(
            local_variables(&ir, &lambda, SuspendLambdaMember::Invoke, &invoke),
            ["p1", "p2"]
        );
    }

    /// The typed `invoke`'s continuation is the overridden `FunctionN.invoke`'s last parameter, so
    /// it takes that role's spelling, not the completion's.
    #[test]
    fn typed_invoke_names_its_function_invoke_values_from_one() {
        let lambda = SuspendLambdaParameters::new(Vec::new(), 2, Vec::new(), None);
        let invoke = [Ty::Int, Ty::String, Ty::obj("Continuation")];
        assert_eq!(
            method_parameters(
                &IrFile::default(),
                &lambda,
                SuspendLambdaMember::Invoke,
                &invoke
            ),
            named(&["p1", "p2", "p3"], &[0, 0, 0])
        );
    }
}
