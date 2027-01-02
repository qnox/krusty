//! JVM spellings of the values a local or anonymous class captures.
//!
//! Common IR records a capture's source identity on its constructor parameter
//! ([`IrConstructorCapture`]); kotlinc's LocalDeclarationsLowering spells the field that stores it,
//! the constructor's `MethodParameters` entry and its `LocalVariableTable` row the same way (`$a`).
//! Every class-file surface that names a capture goes through this module.

use crate::anonymous_context_labels;
use crate::suspend::cps::SuspendLambdaParameters;
use krusty::fir::{CapturedCallableOwner, DeclarationId};
use krusty::fx_hash::HashSet;
use krusty::ir::{
    FunId, IrCapturedReceiver, IrClass, IrConstructorCapture, IrFile, IrLambdaCapture,
    IrLambdaClass, IrParameterIdentity, IrParameterRole,
};
use krusty::types::CapturedContextKind;

#[cfg(test)]
pub(crate) mod constructor_prefix_tests;

/// Names of a receiver transported by the original source constructor. Specialized copies can
/// remove/reorder their own transport; the checked declaration map continues to select the original.
/// Physical storage is optional, so a fieldless capture retains the same semantic spelling.
pub(super) fn constructor_receiver(
    ir: &IrFile,
    owner: DeclarationId,
    parameter: u32,
) -> Option<CaptureNames> {
    constructor_receiver_with_prefix(ir, owner, parameter, true)
}

/// Spelling of a constructor-transported receiver as a parameter of a lifted local callable
/// (`function`), applying kotlinc's rule for captured `constructor-impl` temporaries: lambda
/// literals `$`-prefix `tmp0`, while local and anonymous functions keep `tmp0` unprefixed.
pub(super) fn lifted_constructor_receiver(
    ir: &IrFile,
    function: FunId,
    owner: DeclarationId,
    parameter: u32,
) -> Option<String> {
    constructor_receiver_with_prefix(ir, owner, parameter, prefix_local_capture(ir, function))
        .map(|names| names.field)
}

fn constructor_receiver_with_prefix(
    ir: &IrFile,
    owner: DeclarationId,
    parameter: u32,
    prefix_local_capture: bool,
) -> Option<CaptureNames> {
    let class = *ir
        .checked_classifier_classes
        .get(&owner)
        .or_else(|| ir.checked_enum_entry_classes.get(&owner))?;
    let class = &ir.classes[class as usize];
    let argument = class.ctor_args.get(parameter as usize)?;
    if parameter >= class.constructor_prefix_count
        || argument.provenance != krusty::ir::IrCtorParameterProvenance::Capture
        || argument.capture.as_ref()?.receiver.is_none()
    {
        return None;
    }
    class_captures_with_prefix(ir, class, prefix_local_capture)
        .into_iter()
        .nth(parameter as usize)?
}

/// The names of each capture a local or anonymous `class` stores, by constructor argument (`None`
/// for an argument that is no capture): the field, which is also the constructor's
/// `-java-parameters` entry, and the constructor's local-variable name.
///
/// kotlinc allocates parameter and field IR names in the constructor's physical order, in separate
/// namespaces (`LocalDeclarationsLowering`). A value capture that is only a constructor parameter (a
/// context value read while the instance is built) takes a parameter name and does not consume the
/// field spelling, so the next stored value keeps `$c` on its field while its parameter is
/// `$c$1`. A receiver keeps a disambiguated field spelling even when that receiver has no stored
/// field, while any capture using kotlinc's receiver constructor-parameter convention keeps the
/// unnumbered `$receiver` spelling in `LocalVariableTable`.
pub(super) fn class_captures(ir: &IrFile, class: &IrClass) -> Vec<Option<CaptureNames>> {
    class_captures_with_prefix(ir, class, true)
}

fn class_captures_with_prefix(
    ir: &IrFile,
    class: &IrClass,
    prefix_local_capture: bool,
) -> Vec<Option<CaptureNames>> {
    // Receivers are spelled in the constructor's physical order, so that several enclosing
    // instances number `this$0`, `this$1` among themselves.
    let physical =
        super::ir_emit::capture_order::physical(ir, class, (0..class.ctor_args.len()).collect());
    let receivers = physical
        .iter()
        .filter_map(|&identity| class.ctor_args[identity].capture.as_ref()?.receiver.clone())
        .collect::<Vec<_>>();
    let mut receiver_ordinals = 0..;
    let mut names = class.ctor_args.iter().map(|_| None).collect::<Vec<_>>();
    for &identity in &physical {
        let argument = &class.ctor_args[identity];
        let Some(capture) = argument.capture.as_ref() else {
            continue;
        };
        let ordinal = capture
            .receiver
            .is_some()
            .then(|| receiver_ordinals.next())
            .flatten();
        let (spelled, uses_receiver_lvt) = class_capture(
            ir,
            class,
            capture,
            &receivers,
            ordinal,
            prefix_local_capture,
        );
        let field = spelled.field.clone();
        let numbers_field = argument.field_index.is_some() || capture.receiver.is_some();
        names[identity] = Some((spelled, numbers_field, field, uses_receiver_lvt));
    }
    let mut parameter_taken = HashSet::default();
    let mut field_taken = HashSet::default();
    for identity in physical {
        let Some((capture, stored, field, uses_receiver_lvt)) = names[identity].as_mut() else {
            continue;
        };
        let parameter_name = numbered(field, &mut parameter_taken);
        if !*uses_receiver_lvt {
            capture.parameter = parameter_name;
        }
        if *stored {
            capture.field = numbered(field, &mut field_taken);
        }
    }
    names
        .into_iter()
        .map(|entry| entry.map(|(names, _, _, _)| names))
        .collect()
}

fn numbered(base: &str, taken: &mut HashSet<String>) -> String {
    let name = (0u32..)
        .map(|ordinal| match ordinal {
            0 => base.to_string(),
            _ => format!("{base}${ordinal}"),
        })
        .find(|candidate| !taken.contains(candidate))
        .expect("an unbounded range has an untaken name");
    taken.insert(name.clone());
    name
}

/// The names of one capture before numbering, plus whether its constructor `LocalVariableTable`
/// slot keeps kotlinc's unnumbered `$receiver` spelling: `$a` for a value; a receiver spelled as
/// [`receiver_name`] spells it, unless the class is written in a value-class member or
/// constructor, whose static realizes that receiver as a value (`$arg0`, `$tmp0`).
fn class_capture(
    ir: &IrFile,
    class: &IrClass,
    capture: &IrConstructorCapture,
    receivers: &[IrCapturedReceiver],
    ordinal: Option<usize>,
    prefix_local_capture: bool,
) -> (CaptureNames, bool) {
    let Some(ordinal) = ordinal else {
        return (CaptureNames::value(&capture.source_name, false), false);
    };
    let container = class
        .enclosure
        .and_then(|enclosure| super::lifted_names::enclosure_root(ir, enclosure));
    receiver_capture_entry(
        ir,
        receivers,
        ordinal,
        ReceiverSite {
            container,
            written_in: None,
            prefix_local_capture,
        },
    )
}

/// JVM spelling shared by a stored receiver capture and a lifted callable's capture parameter.
/// Only nested dispatch captures need a caller-supplied occurrence ordinal.
fn receiver_name(receiver: &IrCapturedReceiver, dispatch: usize) -> String {
    match receiver {
        IrCapturedReceiver::Enclosing { .. } => format!("this${dispatch}"),
        IrCapturedReceiver::Callable { label, .. } | IrCapturedReceiver::Lambda(Some(label)) => {
            format!("$this_{label}")
        }
        IrCapturedReceiver::SuspendLambda(Some(label)) => format!("$$this${label}"),
        IrCapturedReceiver::Lambda(None) | IrCapturedReceiver::SuspendLambda(None) => {
            "$this".to_string()
        }
        IrCapturedReceiver::Context { kind, types, index } => match kind {
            CapturedContextKind::Anonymous | CapturedContextKind::FunctionType => {
                format!(
                    "${}",
                    anonymous_context_labels::label_at(types, *index as usize)
                )
            }
            CapturedContextKind::LegacyReceiver => format!("$$context_receiver_{index}"),
        },
    }
}

/// A lifted callable's captured implicit receiver as kotlinc spells it: its local/parameter
/// name (including whether a lambda class's constructor takes it as `$receiver`), or `None` when
/// `function` publishes no origin for that receiver.
///
/// Lambda literals (`{ ... }`) `$`-prefix every capture parameter, whereas anonymous and local
/// functions keep a captured local variable (such as `constructor-impl`'s `tmp0`) unprefixed and
/// `$`-prefix captured parameters (such as a member `-impl`'s `arg0`).
pub(super) fn lifted_receiver(
    ir: &IrFile,
    function: FunId,
    ordinal: usize,
) -> Option<(String, bool)> {
    lifted_receiver_with_prefix(ir, function, ordinal, prefix_local_capture(ir, function))
}

fn prefix_local_capture(ir: &IrFile, function: FunId) -> bool {
    ir.lambda_origins
        .get(&function)
        .is_some_and(|origin| origin.form == krusty::ir::IrLambdaForm::Literal)
}

/// The field name kotlinc gives a lifted callable's captured implicit receiver on an anonymous
/// lambda class (always `$`-prefixed for realized value-class receivers, matching captured
/// values).
pub(super) fn lifted_receiver_field(
    ir: &IrFile,
    function: FunId,
    ordinal: usize,
) -> Option<(String, bool)> {
    lifted_receiver_with_prefix(ir, function, ordinal, true)
}

fn lifted_receiver_with_prefix(
    ir: &IrFile,
    function: FunId,
    ordinal: usize,
    prefix_local_capture: bool,
) -> Option<(String, bool)> {
    let receivers = &ir.facts(function).params.as_ref()?.captured_receivers;
    receivers.get(ordinal)?;
    let container = super::lifted_names::root_container(ir, function);
    Some(realized_receiver(
        ir,
        receivers,
        ordinal,
        ReceiverSite {
            container,
            written_in: Some(function),
            prefix_local_capture,
        },
    ))
}

/// The field a lambda class stores its capture `field` in, and the constructor parameter that
/// passes it: `$a` for a captured value; a captured receiver spelled as [`lifted_receiver`] spells
/// it, from the lambda's own record of the receivers and of where it was lifted from.
pub(super) fn lambda_class_capture(
    ir: &IrFile,
    lambda: &IrLambdaClass,
    field: usize,
) -> Option<CaptureNames> {
    Some(match lambda.captures.get(field)? {
        IrLambdaCapture::Value {
            source_name,
            inlined,
            ..
        } => CaptureNames::value(source_name, *inlined),
        &IrLambdaCapture::ConstructorReceiver { owner, parameter } => {
            constructor_receiver(ir, owner, parameter)?
        }
        &IrLambdaCapture::Receiver(ordinal) => {
            let container = lambda
                .lifting_root
                .as_ref()
                .and_then(|root| super::lifted_names::root_container_at(ir, root));
            receiver_capture(
                ir,
                &lambda.captured_receivers,
                ordinal as usize,
                ReceiverSite {
                    container,
                    written_in: Some(lambda.invoke),
                    prefix_local_capture: true,
                },
            )
        }
    })
}

/// The field a suspend lambda's class stores `capture`, one of its constructor's recorded captures,
/// in, and the constructor parameter that passes it: spelled like [`lambda_class_capture`], from
/// the receiver origins and lifting root the class's parameter record keeps.
pub(super) fn suspend_lambda_capture(
    ir: &IrFile,
    parameters: &SuspendLambdaParameters,
    capture: &IrParameterIdentity,
) -> CaptureNames {
    if let Some((owner, parameter)) = capture.constructor_receiver() {
        return constructor_receiver(ir, owner, parameter)
            .expect("a captured constructor receiver keeps its exact original prefix");
    }
    match capture.role {
        IrParameterRole::CapturedValue { .. } => CaptureNames::value(
            capture
                .source_name
                .as_deref()
                .expect("a suspend lambda's captured value keeps its source name"),
            capture.provenance == krusty::ir::IrParameterProvenance::InlinedCapture,
        ),
        IrParameterRole::CapturedReceiver { ordinal } => {
            let container = parameters
                .lifting_root
                .as_ref()
                .and_then(|root| super::lifted_names::root_container_at(ir, root));
            receiver_capture(
                ir,
                &parameters.captured_receivers,
                ordinal as usize,
                ReceiverSite {
                    container,
                    written_in: None,
                    prefix_local_capture: true,
                },
            )
        }
        role => panic!("a suspend lambda's constructor captures no {role:?}"),
    }
}

/// The field a class stores a capture in and the constructor parameter that passes it.
pub(super) struct CaptureNames {
    pub(super) field: String,
    pub(super) parameter: String,
}

impl CaptureNames {
    /// A captured value: `$` before its source name, for both.
    fn value(source_name: &str, inlined: bool) -> Self {
        let suffix = if inlined { "$inlined" } else { "" };
        let name = format!("${source_name}{suffix}");
        Self {
            parameter: name.clone(),
            field: name,
        }
    }
}

/// Receiver `ordinal` of `receivers` stored by a class written in `container`: named as
/// [`realized_receiver`] names it, and passed as `$receiver` where kotlinc's receiver convention
/// applies.
fn receiver_capture(
    ir: &IrFile,
    receivers: &[IrCapturedReceiver],
    ordinal: usize,
    site: ReceiverSite,
) -> CaptureNames {
    receiver_capture_entry(ir, receivers, ordinal, site).0
}

fn receiver_capture_entry(
    ir: &IrFile,
    receivers: &[IrCapturedReceiver],
    ordinal: usize,
    site: ReceiverSite,
) -> (CaptureNames, bool) {
    let (field, receiver) = realized_receiver(ir, receivers, ordinal, site);
    (
        CaptureNames {
            parameter: if receiver {
                "$receiver".to_string()
            } else {
                field.clone()
            },
            field,
        },
        receiver,
    )
}

/// How a value-class static realizes its receiver: as a carrier parameter or a local temporary.
enum ValueClassReceiver {
    /// Carrier parameter of a lowered member or accessor (`arg0`).
    Parameter(String),
    /// Temporary local variable of a lowered `constructor-impl` (`tmp0` or `tmp0_$this`).
    Local(String),
}

/// Receiver `ordinal` of `receivers`, captured by a callable lifted out of `container`.
///
/// kotlinc lowers a value class's members and constructors to statics before it lifts what they
/// declare, so the receivers of such a declaration are no receivers any more but values held by
/// that static: a member's or accessor's carrier parameter (`arg0`), or the temporary a
/// `constructor-impl` holds it in (`tmp0` / `tmp0_$this`). `LocalDeclarationsLowering` always
/// `$`-prefixes a captured parameter (`$arg0`) and a field or lambda-literal capture (`$tmp0`),
/// while a named local function or anonymous function keeps a captured local unprefixed (`tmp0`).
/// That holds through any local or anonymous class between: the static's value is captured into each
/// class in turn, so the instance of the value class is a value wherever it is captured. The
/// declaration's own extension receiver keeps its `$this_name`. A local function is lifted, not
/// lowered to a static, so its extension receiver stays one.
fn realized_receiver(
    ir: &IrFile,
    receivers: &[IrCapturedReceiver],
    ordinal: usize,
    site: ReceiverSite,
) -> (String, bool) {
    let ReceiverSite {
        container,
        written_in,
        prefix_local_capture,
    } = site;
    let receiver = &receivers[ordinal];
    if let Some(value) = realized_instance(ir, receiver, container) {
        let name = match value {
            ValueClassReceiver::Parameter(value) => format!("${value}"),
            ValueClassReceiver::Local(value) => {
                if prefix_local_capture {
                    format!("${value}")
                } else {
                    value
                }
            }
        };
        return (name, false);
    }
    // Only the enclosing instances still captured as instances number kotlinc's `this$N`.
    let dispatch = receivers[..ordinal]
        .iter()
        .filter(|receiver| matches!(receiver, IrCapturedReceiver::Enclosing { .. }))
        .filter(|receiver| realized_instance(ir, receiver, container).is_none())
        .count();
    // A suspend lambda passed to an inline parameter is no suspend lambda class where it is
    // written, so its receiver is captured as any lambda's receiver is.
    let inlined_suspend_lambda = match (receiver, written_in) {
        (IrCapturedReceiver::SuspendLambda(Some(label)), Some(function))
            if receiver_lambda_is_inlined(ir, function, label) =>
        {
            Some(IrCapturedReceiver::Lambda(Some(label.clone())))
        }
        _ => None,
    };
    let name = receiver_name(
        inlined_suspend_lambda.as_ref().unwrap_or(receiver),
        dispatch,
    );
    match receiver {
        IrCapturedReceiver::Callable {
            owner: CapturedCallableOwner::Declaration,
            ..
        } if container
            .is_some_and(|container| value_class_receiver_value(ir, container).is_some()) =>
        {
            (name, false)
        }
        _ => (name, uses_receiver_constructor_parameter(receiver)),
    }
}

/// Where a captured receiver is stored: the function its class is lifted out of, and the callable
/// whose body writes the class, when that is known.
#[derive(Clone, Copy)]
struct ReceiverSite {
    container: Option<FunId>,
    written_in: Option<FunId>,
    /// Whether `LocalDeclarationsLowering` `$`-prefixes a captured local of a value-class static.
    prefix_local_capture: bool,
}

/// Whether the suspend lambda labelled `label`, the nearest one enclosing `function`, is passed to
/// an inline parameter.
fn receiver_lambda_is_inlined(ir: &IrFile, function: FunId, label: &str) -> bool {
    let mut current = function;
    while let Some(
        krusty::ir::IrEnclosure::Lambda(enclosing) | krusty::ir::IrEnclosure::Function(enclosing),
    ) = ir.lambda_written_in(current)
    {
        let labelled = ir
            .lambda_origins
            .get(&enclosing)
            .is_some_and(|origin| origin.label.as_deref() == Some(label));
        if labelled {
            return crate::inline_parameters::inlined_lambda_implementations(ir)
                .contains(&enclosing);
        }
        current = enclosing;
    }
    false
}

/// The value a value-class static realizes the enclosing instance `receiver` as, when a callable
/// or class lifted out of `container` captures it: `container` itself, or the member of a local
/// or anonymous class further out, belongs to the instance's class and is such a static.
fn realized_instance(
    ir: &IrFile,
    receiver: &IrCapturedReceiver,
    container: Option<FunId>,
) -> Option<ValueClassReceiver> {
    let IrCapturedReceiver::Enclosing { classifier, .. } = receiver else {
        return None;
    };
    let member = super::lifted_names::classifier_member(ir, container?, *classifier)?;
    value_class_receiver_value(ir, member)
}

/// The value the value-class static `container` realizes its receiver as. kotlinc's
/// `JvmInlineClassLowering` passes a member's receiver as the carrier parameter it names `arg0`,
/// and holds a constructor's in the `constructor-impl`'s first temporary: `tmp0` for the primary
/// constructor running the `init` blocks, `tmp0_$this` after the name hint a secondary
/// constructor gives it.
fn value_class_receiver_value(ir: &IrFile, container: FunId) -> Option<ValueClassReceiver> {
    if ir.jvm_value_class_receiver_impls.contains(&container) {
        let carrier = ir
            .function_parameter_identities(container)
            .and_then(<[_]>::first)
            .expect("a value-class receiver implementation leads with its carrier");
        let name = super::parameter_names::local_variable(carrier, "")
            .expect("a value-class carrier parameter is named");
        return Some(ValueClassReceiver::Parameter(name));
    }
    Some(ValueClassReceiver::Local(
        match ir.jvm_value_class_constructor_impls.get(&container)? {
            0 => "tmp0".to_string(),
            _ => "tmp0_$this".to_string(),
        },
    ))
}

/// Whether kotlinc calls the capture's constructor parameter `$receiver` instead of giving it the
/// same spelling as its field.
fn uses_receiver_constructor_parameter(receiver: &IrCapturedReceiver) -> bool {
    matches!(
        receiver,
        IrCapturedReceiver::Enclosing { .. } | IrCapturedReceiver::Callable { .. }
    )
}
