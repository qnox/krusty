//! The anonymous objects an inlined body constructs, regenerated for the call site: kotlinc's
//! `MethodInliner` hands each one to an `AnonymousObjectTransformer` as it meets the object's `new`
//! (`handleAnonymousObjectRegeneration`) and renames the body's references to the copy.
//!
//! Each `new` is paired with the constructor call that initializes the value it pushed, found by
//! following that uninitialized value through the body's frames: constructions nest and interleave,
//! so neither instruction order nor the class name can pair them.

use crate::fx_hash::HashMap;
use std::collections::BTreeSet;

use crate::jvm::bytecode_passes::analysis::{
    analyze_with, AnalyzerError, AnalyzerOptions, At, BasicInterpreter, BasicValue, Interpreter,
    PlainFrames, Value,
};
use crate::jvm::bytecode_passes::descriptors;
use crate::jvm::method_node::{Insn, MethodNode, Node};

use super::anonymous_object::{MalformedType, TypeRemapper};
use super::class_roles::ClassRoles;
use super::RegenerationError;
use super::{InlineError, Lambda, Parameters};

const NEW: u8 = 0xbb;
const INVOKESPECIAL: u8 = 0xb7;
const INVOKESTATIC: u8 = 0xb8;
const GETSTATIC: u8 = 0xb2;
const INTRINSICS: &str = "kotlin/jvm/internal/Intrinsics";

/// The class an inlined call site got back from regenerating one anonymous object.
#[derive(Clone)]
pub struct RegeneratedObject {
    pub name: String,
    pub constructor_desc: String,
    /// The order the copy's constructor takes the passed lambdas' captured values in, as positions
    /// in the lambdas it was given.
    pub lambda_order: Vec<usize>,
    /// A method of the copy still calls `reifiedOperationMarker`, so the caller keeps
    /// `needClassReification` for its own caller to specialize.
    pub reified_parameters_remain: bool,
}

/// An inline lambda one of an object's constructor arguments passes, which the copy inlines
/// (kotlinc's `capturedLambdasToInline`).
pub struct ObjectLambda<'a> {
    /// The constructor argument it is passed as, by index.
    pub argument: usize,
    pub lambda: &'a Lambda,
}

/// Where the objects of one inlined call are regenerated.
pub trait AnonymousObjects {
    /// Regenerate `class`, which the body constructs through `constructor_desc` passing `lambdas`
    /// and, at the arguments `suspend_values`, function values of inline suspend parameters the
    /// call does not inline: the copy's name and the descriptor of its constructor. The copy takes
    /// each lambda's captured values, in order, after the arguments that are not lambdas.
    fn regenerate(
        &mut self,
        class: &str,
        constructor_desc: &str,
        lambdas: &[ObjectLambda<'_>],
        suspend_values: &[usize],
        prior_classes: &[(String, String)],
    ) -> Result<RegeneratedObject, InlineError>;

    /// Regenerate `class`, which the body loads with `getstatic INSTANCE` rather than `new`. The
    /// copy's constructor is the original's; nothing at this instruction passes a lambda.
    fn regenerate_singleton(
        &mut self,
        class: &str,
        prior_classes: &[(String, String)],
    ) -> Result<RegeneratedObject, InlineError> {
        let _ = (class, prior_classes);
        Err(InlineError::Regeneration(RegenerationError::Unsupported(
            "an anonymous singleton",
        )))
    }

    /// Regenerate the `$WhenMappings` table `class.field` an inlined body reads with
    /// `getstatic`, one copy for each read (kotlinc's `WhenMappingTransformationInfo`): the name
    /// of the copy, which holds that table alone. `None` keeps the dependency's own table.
    fn regenerate_when_mapping(
        &mut self,
        class: &str,
        field: &str,
    ) -> Result<Option<String>, InlineError> {
        let _ = (class, field);
        Ok(None)
    }

    /// Whether the callee was compiled with the call site's module (kotlinc's `sameModule`). Its
    /// objects are then reused as they are unless this call must specialize them; a dependency's
    /// objects are always regenerated.
    fn same_module(&self) -> bool {
        false
    }

    /// Whether the body is a method of an object the call site regenerates (kotlinc's
    /// `classRegeneration`): every object it constructs is then regenerated with it
    /// (`capturedOuterRegenerated`), whichever module compiled it.
    fn class_regeneration(&self) -> bool {
        false
    }
}

/// A constructor call whose object takes lambdas: the call is completed once the lambdas' loads are
/// gone ([`complete_constructor_calls`]), since until then the body passes them as the original
/// constructor takes them.
#[derive(Debug, PartialEq)]
pub(super) struct PendingConstructor {
    class: String,
    desc: String,
    captured_loads: Vec<Insn>,
}

impl PendingConstructor {
    /// Whether this is the constructor of `class`, the copy that keeps the call's lambdas.
    pub(super) fn constructs(&self, class: &str) -> bool {
        self.class == class
    }
}

/// Regenerate every anonymous object `node` constructs and rename the references to it. Each
/// `new`, in instruction order as kotlinc visits them, takes a fresh copy; its own constructor
/// call is renamed to that copy, and every other reference names the latest copy of its class.
/// A constructor call that passes some of `lambdas` keeps its descriptor until
/// [`complete_constructor_calls`].
pub(super) fn regenerate_objects(
    node: &mut MethodNode,
    parameters: &Parameters,
    lambdas: &[Lambda],
    classes: &dyn ClassRoles,
    objects: &mut dyn AnonymousObjects,
) -> Result<Vec<PendingConstructor>, InlineError> {
    let constructions = pair_constructions(node, parameters, classes)?;
    let mut remapper = TypeRemapper::default();
    let mut pending = Vec::new();
    // The copy and its constructor descriptor, by the index of the `new` that made it.
    let mut copies: HashMap<usize, (String, String)> = HashMap::default();
    // An object regenerated later in this body can capture one regenerated earlier. Its fields,
    // constructor, and methods must name the earlier copy, not the dependency class.
    let mut prior_classes = Vec::new();
    // `new` / `getstatic INSTANCE` sites whose copy still uses a reified parameter.
    let mut reemit_markers = Vec::new();
    let marker_sites = need_class_reification_sites(node);
    // The object event each marker asks to be specialized for this call. A marker whose object
    // is not one the class roles authenticate is refused before anything is regenerated.
    let marker_targets = reification_targets(node, &marker_sites, &constructions, classes)?;
    // The `new`s of objects a same-module body constructs that this call reuses unchanged.
    let mut reused = BTreeSet::new();
    for at in 0..node.nodes.len() {
        let specialize = marker_targets.contains(&at);
        if let Some(owner) = anonymous_singleton_owner(node, at, classes) {
            if objects.same_module() && !specialize {
                continue;
            }
            let copy = objects.regenerate_singleton(&owner, &prior_classes)?;
            crate::trace_compiler!(
                "splice",
                "singleton {owner} -> {} remain={}",
                copy.name,
                copy.reified_parameters_remain
            );
            remapper.add_mapping(&owner, &copy.name);
            prior_classes.push((owner, copy.name.clone()));
            if copy.reified_parameters_remain {
                reemit_markers.push(at);
            }
            let Node::Insn(insn) = &mut node.nodes[at] else {
                unreachable!("a singleton load is a field instruction")
            };
            remapper.remap_insn(insn).map_err(malformed)?;
            continue;
        }
        if !objects.same_module() {
            if let Some((owner, field)) = when_mapping_read(node, at, classes) {
                if let Some(copy) = objects.regenerate_when_mapping(&owner, &field)? {
                    let Node::Insn(Insn::Field { owner, .. }) = &mut node.nodes[at] else {
                        unreachable!("a table read is a field instruction")
                    };
                    *owner = copy.into();
                }
                continue;
            }
        }
        let Node::Insn(insn) = &mut node.nodes[at] else {
            continue;
        };
        if let Some(&constructor) = constructions.by_new.get(&at) {
            let Insn::Type { class, .. } = insn else {
                unreachable!("a construction starts at a `new`")
            };
            let passed = &constructions.lambdas[&constructor];
            // kotlinc's `shouldRegenerate(sameModule)`: an object that takes none of the call's
            // functional arguments (its lambdas, or a value of an inline suspend parameter), needs no reification, is not constructed by a regenerated object, and
            // captures no object regenerated here is reused.
            if objects.same_module()
                && !objects.class_regeneration()
                && passed.is_empty()
                && constructions.suspend_values[&constructor].is_empty()
                && !specialize
                && !captures_regenerated_object(
                    &constructions.descriptors[&constructor],
                    &prior_classes,
                )
            {
                reused.insert(at);
                continue;
            }
            let object_lambdas: Vec<ObjectLambda<'_>> = passed
                .iter()
                .map(|&(argument, lambda)| ObjectLambda {
                    argument,
                    lambda: &lambdas[lambda],
                })
                .collect();
            let copy = objects.regenerate(
                class,
                &constructions.descriptors[&constructor],
                &object_lambdas,
                &constructions.suspend_values[&constructor],
                &prior_classes,
            )?;
            if !passed.is_empty() {
                pending.push(PendingConstructor {
                    class: copy.name.clone(),
                    desc: copy.constructor_desc.clone(),
                    captured_loads: captured_loads(parameters, lambdas, passed, &copy.lambda_order),
                });
            }
            if copy.reified_parameters_remain {
                reemit_markers.push(at);
            }
            remapper.add_mapping(class, &copy.name);
            prior_classes.push((class.to_string(), copy.name.clone()));
            *class = copy.name.clone().into();
            copies.insert(at, (copy.name, copy.constructor_desc));
        } else if let Some(new) = constructions
            .by_constructor
            .get(&at)
            .filter(|new| !reused.contains(*new))
        {
            let Insn::Method { owner, desc, .. } = insn else {
                unreachable!("a construction ends at an `<init>` call")
            };
            let (name, new_desc) = &copies[new];
            *owner = name.clone().into();
            if constructions.lambdas[&at].is_empty() {
                *desc = new_desc.clone().into();
            }
        } else {
            remapper.remap_insn(insn).map_err(malformed)?;
        }
    }
    for block in &mut node.try_catch_blocks {
        if let Some(class) = &mut block.catch_type {
            *class = remapper.map_type(class).map_err(malformed)?.into();
        }
    }
    for local in &mut node.local_variables {
        local.desc = remapper.map_desc(&local.desc).map_err(malformed)?;
    }
    remove_nodes(node, &marker_sites);
    insert_reification_markers(node, &marker_sites, &reemit_markers);
    Ok(pending)
}

/// Whether a constructor `descriptor` takes an object regenerated earlier in the same body
/// (kotlinc's `capturesAnonymousObjectThatMustBeRegenerated`).
fn captures_regenerated_object(descriptor: &str, prior_classes: &[(String, String)]) -> bool {
    descriptors::argument_types(descriptor).is_some_and(|arguments| {
        arguments.iter().any(|argument| {
            prior_classes.iter().any(|(original, _)| {
                argument
                    .strip_prefix('L')
                    .and_then(|rest| rest.strip_suffix(';'))
                    == Some(original.as_str())
            })
        })
    })
}

/// `getstatic owner.INSTANCE` of an anonymous object, the owner's internal name.
fn anonymous_singleton_owner(
    node: &MethodNode,
    at: usize,
    classes: &dyn ClassRoles,
) -> Option<String> {
    match &node.nodes[at] {
        Node::Insn(Insn::Field {
            op: GETSTATIC,
            owner,
            name,
            ..
        }) if name == "INSTANCE" && classes.is_anonymous_object(owner) => Some(owner.to_string()),
        _ => None,
    }
}

/// `getstatic owner.field` of a `$WhenMappings` table, as the owner's class file declares the
/// class: the owner and the table's field name.
fn when_mapping_read(
    node: &MethodNode,
    at: usize,
    classes: &dyn ClassRoles,
) -> Option<(String, String)> {
    match &node.nodes[at] {
        Node::Insn(Insn::Field {
            op: GETSTATIC,
            owner,
            name,
            ..
        }) if classes.is_when_mappings(owner) => Some((owner.to_string(), name.to_string())),
        _ => None,
    }
}

/// Reachable `invokestatic Intrinsics.needClassReification()V` instructions, in order.
fn need_class_reification_sites(node: &MethodNode) -> Vec<usize> {
    node.nodes
        .iter()
        .enumerate()
        .filter_map(|(at, entry)| match entry {
            Node::Insn(insn) if is_need_class_reification(insn) => Some(at),
            _ => None,
        })
        .collect()
}

pub(super) fn is_need_class_reification(insn: &Insn) -> bool {
    matches!(insn, Insn::Method { op: INVOKESTATIC, owner, name, desc, interface }
        if !*interface && owner == INTRINSICS && name == "needClassReification" && desc == "()V")
}

/// The object event each `needClassReification` marker asks to be specialized (kotlinc's
/// `awaitClassReification`): the next anonymous object construction or anonymous singleton load,
/// as the class roles authenticate them, which are the events regeneration consumes the marker at.
/// The marker stays pending through every other instruction, an ordinary allocation or singleton
/// load among them. A marker no such event follows names an object this call cannot regenerate:
/// its reified operations would stay unspecialized, so the inline is refused.
fn reification_targets(
    node: &MethodNode,
    marker_sites: &[usize],
    constructions: &Constructions,
    classes: &dyn ClassRoles,
) -> Result<Vec<usize>, InlineError> {
    marker_sites
        .iter()
        .map(|&site| {
            let events = site + 1..node.nodes.len();
            if let Some(at) = events
                .clone()
                .find(|&at| is_anonymous_object_event(node, at, constructions, classes))
            {
                return Ok(Some(at));
            }
            // kotlinc answers a marker by a class's spelling too: the object it leads to is
            // not regenerated, and the marker is dropped with its reified operations unspecialized.
            if events
                .into_iter()
                .any(|at| names_spelled_sam_wrapper(node, at, classes))
            {
                return Ok(None);
            }
            crate::trace_compiler!("splice", "unresolved reification marker at {site}");
            Err(InlineError::UnreifiedClass)
        })
        .filter_map(Result::transpose)
        .collect()
}

/// Whether instruction `at` constructs or loads the singleton of a class that is regenerated by no
/// role of its declaration, but is left alone for the spelling of a SAM wrapper.
fn names_spelled_sam_wrapper(node: &MethodNode, at: usize, classes: &dyn ClassRoles) -> bool {
    match &node.nodes[at] {
        Node::Insn(Insn::Type { op: NEW, class }) => classes.is_spelled_as_sam_wrapper(class),
        Node::Insn(Insn::Field {
            op: GETSTATIC,
            owner,
            name,
            ..
        }) => name == "INSTANCE" && classes.is_spelled_as_sam_wrapper(owner),
        _ => false,
    }
}

/// Whether instruction `at` constructs an anonymous object (a `new` paired with its constructor
/// call) or loads an anonymous singleton, by the class roles: the events regeneration handles.
fn is_anonymous_object_event(
    node: &MethodNode,
    at: usize,
    constructions: &Constructions,
    classes: &dyn ClassRoles,
) -> bool {
    if anonymous_singleton_owner(node, at, classes).is_some() {
        return true;
    }
    constructions.by_new.contains_key(&at)
        && matches!(&node.nodes[at], Node::Insn(Insn::Type { class, .. })
            if classes.is_anonymous_object(class))
}

fn remove_nodes(node: &mut MethodNode, indices: &[usize]) {
    for &at in indices.iter().rev() {
        node.nodes.remove(at);
    }
}

/// Put `needClassReification` back immediately before each site whose copy still uses a reified
/// parameter. `removed` are the original marker indices, deleted before this runs.
fn insert_reification_markers(node: &mut MethodNode, removed: &[usize], sites: &[usize]) {
    let mut adjusted: Vec<usize> = sites
        .iter()
        .map(|&site| site - removed.iter().filter(|&&marker| marker < site).count())
        .collect();
    adjusted.sort_unstable();
    adjusted.dedup();
    for site in adjusted.into_iter().rev() {
        node.nodes.insert(site, reification_marker());
    }
}

fn reification_marker() -> Node {
    Node::Insn(Insn::Method {
        op: INVOKESTATIC,
        owner: INTRINSICS.to_string().into(),
        name: "needClassReification".to_string().into(),
        desc: "()V".to_string().into(),
        interface: false,
    })
}

/// The loads of every value the `passed` lambdas capture, from the body's captured parameters, in
/// the order the copy's constructor takes them.
fn captured_loads(
    parameters: &Parameters,
    lambdas: &[Lambda],
    passed: &[(usize, usize)],
    order: &[usize],
) -> Vec<Insn> {
    let mut loads = Vec::new();
    for &(_, lambda) in order.iter().map(|&position| &passed[position]) {
        for index in lambdas[lambda].captured.clone() {
            let slot = parameters.real_size()
                + parameters.captured[..index]
                    .iter()
                    .map(|parameter| parameter.category.words() as u16)
                    .sum::<u16>();
            loads.push(Insn::Var {
                op: parameters.captured[index].category.load_op(),
                slot,
            });
        }
    }
    loads
}

/// kotlinc's constructor call of a copy that inlines lambdas, once the lambdas' loads are gone:
/// the lambdas' captured values are loaded in their place and the copy's own constructor is called.
pub(super) fn complete_constructor_calls(
    node: &mut MethodNode,
    pending: Vec<PendingConstructor>,
) -> Result<(), InlineError> {
    for constructor in pending {
        let at = node
            .nodes
            .iter()
            .position(|entry| {
                matches!(entry, Node::Insn(Insn::Method { op: INVOKESPECIAL, owner, name, .. })
                    if name == "<init>" && *owner == constructor.class)
            })
            .ok_or(InlineError::UnpairedAnonymousObject)?;
        let Node::Insn(Insn::Method { desc, .. }) = &mut node.nodes[at] else {
            unreachable!("the position is a constructor call");
        };
        *desc = constructor.desc.into();
        node.nodes.splice(
            at..at,
            constructor.captured_loads.into_iter().map(Node::Insn),
        );
    }
    Ok(())
}

fn malformed(malformed: MalformedType) -> InlineError {
    InlineError::Regeneration(RegenerationError::Malformed(malformed))
}

/// Each anonymous `new` and the `<init>` call that initializes it, by instruction index.
struct Constructions {
    by_new: HashMap<usize, usize>,
    by_constructor: HashMap<usize, usize>,
    /// The descriptor each constructor call is made through.
    descriptors: HashMap<usize, String>,
    /// The inline lambdas each constructor call passes, as `(argument, lambda)`.
    lambdas: HashMap<usize, Vec<(usize, usize)>>,
    /// The arguments of each constructor call that pass a function value of an inline suspend
    /// parameter the call does not inline.
    suspend_values: HashMap<usize, Vec<usize>>,
}

/// Pair every reachable anonymous `new` in `node` with the one `<init>` call whose receiver is the
/// value it pushed. A constructor call whose receiver may come from another `new` (or none), a
/// `new` initialized by two calls, and a `new` no call initializes are all refused, as is a lambda
/// passed to one constructor twice.
fn pair_constructions(
    node: &MethodNode,
    parameters: &Parameters,
    classes: &dyn ClassRoles,
) -> Result<Constructions, InlineError> {
    let unpaired = || InlineError::UnpairedAnonymousObject;
    let mut constructions = Constructions {
        by_new: HashMap::default(),
        by_constructor: HashMap::default(),
        descriptors: HashMap::default(),
        lambdas: HashMap::default(),
        suspend_values: HashMap::default(),
    };
    let constructs = node.instructions().any(|insn| {
        matches!(insn, Insn::Type { op: NEW, class } if classes.is_regenerated(class))
            || matches!(insn, Insn::Method { op: INVOKESPECIAL, owner, name, .. }
                if name == "<init>" && classes.is_regenerated(owner))
    });
    if !constructs {
        return Ok(constructions);
    }
    // The reachability `markPlacesForInlineAndRemoveInlinable` sees, which deletes the rest.
    let options = AnalyzerOptions {
        prune_exception_edges: true,
        ..AnalyzerOptions::default()
    };
    let frames = analyze_with(
        node,
        "fake",
        &mut ConstructionInterpreter {
            parameters,
            classes,
        },
        &mut PlainFrames,
        options,
    )
    .map_err(|error| InlineError::Analysis(error.message))?;
    let mut news = Vec::new();
    for (at, entry) in node.nodes.iter().enumerate() {
        let Some(frame) = frames.get(at) else {
            // Unreachable, so deleted with the rest of the dead code.
            continue;
        };
        match entry {
            Node::Insn(Insn::Type { op: NEW, class }) if classes.is_regenerated(class) => {
                news.push(at);
            }
            Node::Insn(Insn::Method {
                op: INVOKESPECIAL,
                owner,
                name,
                desc,
                ..
            }) if name == "<init>" && classes.is_regenerated(owner) => {
                let arguments = descriptors::argument_types(desc)
                    .ok_or_else(|| malformed(MalformedType(desc.to_string())))?
                    .len();
                let stack = &frame.stack;
                let receiver = stack
                    .len()
                    .checked_sub(arguments + 1)
                    .map(|index| &stack[index]);
                let Some(ConstructionValue::Uninitialized(sites, _)) = receiver else {
                    return Err(unpaired());
                };
                let [new] = sites.iter().copied().collect::<Vec<_>>()[..] else {
                    return Err(unpaired());
                };
                if constructions.by_new.insert(new, at).is_some() {
                    return Err(unpaired());
                }
                let mut passed: Vec<(usize, usize)> = Vec::new();
                let mut suspend_values = Vec::new();
                for (argument, value) in stack[stack.len() - arguments..].iter().enumerate() {
                    match value {
                        ConstructionValue::Lambda(lambda, _) => {
                            if passed.iter().any(|&(_, known)| known == *lambda) {
                                return Err(InlineError::LambdaParameterAccess);
                            }
                            passed.push((argument, *lambda));
                        }
                        ConstructionValue::SuspendValue(_) => suspend_values.push(argument),
                        _ => {}
                    }
                }
                constructions.by_constructor.insert(at, new);
                constructions.descriptors.insert(at, desc.to_string());
                constructions.lambdas.insert(at, passed);
                constructions.suspend_values.insert(at, suspend_values);
            }
            _ => {}
        }
    }
    if news.len() != constructions.by_new.len() {
        return Err(unpaired());
    }
    Ok(constructions)
}

/// A value of the body: a plain value, the uninitialized result of one of the anonymous `new`s at
/// these indices (more than one only where paths from different `new`s join), one of the call's
/// inline lambdas, or a function value of an inline suspend parameter the call does not inline.
#[derive(Clone, Debug, PartialEq)]
enum ConstructionValue {
    Basic(BasicValue),
    Uninitialized(BTreeSet<usize>, BasicValue),
    Lambda(usize, BasicValue),
    SuspendValue(BasicValue),
}

impl ConstructionValue {
    fn basic(&self) -> &BasicValue {
        match self {
            ConstructionValue::Basic(value)
            | ConstructionValue::Uninitialized(_, value)
            | ConstructionValue::Lambda(_, value)
            | ConstructionValue::SuspendValue(value) => value,
        }
    }
}

impl Value for ConstructionValue {
    fn size(&self) -> usize {
        self.basic().size()
    }
}

fn plain(value: Option<BasicValue>) -> Option<ConstructionValue> {
    value.map(ConstructionValue::Basic)
}

/// A `BasicInterpreter` that follows each anonymous `new`'s value and each inline lambda through
/// copies.
struct ConstructionInterpreter<'a> {
    parameters: &'a Parameters,
    classes: &'a dyn ClassRoles,
}

impl Interpreter for ConstructionInterpreter<'_> {
    type V = ConstructionValue;

    fn new_value(&mut self, ty: Option<&str>) -> Option<ConstructionValue> {
        plain(BasicInterpreter.new_value(ty))
    }

    fn new_parameter_value(&mut self, slot: usize, ty: &str) -> ConstructionValue {
        let value = BasicInterpreter.new_parameter_value(slot, ty);
        match self.parameters.lambda_at(slot) {
            Some(lambda) => ConstructionValue::Lambda(lambda, value),
            None if self.parameters.non_inline_suspend_at(slot) => {
                ConstructionValue::SuspendValue(value)
            }
            None => ConstructionValue::Basic(value),
        }
    }

    fn new_operation(&mut self, at: &At) -> Result<ConstructionValue, AnalyzerError> {
        let value = BasicInterpreter.new_operation(at)?;
        Ok(match at.insn {
            Insn::Type { op: NEW, class } if self.classes.is_regenerated(class) => {
                ConstructionValue::Uninitialized(BTreeSet::from([at.index]), value)
            }
            _ => ConstructionValue::Basic(value),
        })
    }

    fn copy_operation(
        &mut self,
        _at: &At,
        value: &ConstructionValue,
    ) -> Result<ConstructionValue, AnalyzerError> {
        Ok(value.clone())
    }

    fn unary_operation(
        &mut self,
        at: &At,
        value: &ConstructionValue,
    ) -> Result<Option<ConstructionValue>, AnalyzerError> {
        Ok(plain(BasicInterpreter.unary_operation(at, value.basic())?))
    }

    fn binary_operation(
        &mut self,
        at: &At,
        first: &ConstructionValue,
        second: &ConstructionValue,
    ) -> Result<Option<ConstructionValue>, AnalyzerError> {
        Ok(plain(BasicInterpreter.binary_operation(
            at,
            first.basic(),
            second.basic(),
        )?))
    }

    fn ternary_operation(
        &mut self,
        at: &At,
        first: &ConstructionValue,
        second: &ConstructionValue,
        third: &ConstructionValue,
    ) -> Result<Option<ConstructionValue>, AnalyzerError> {
        Ok(plain(BasicInterpreter.ternary_operation(
            at,
            first.basic(),
            second.basic(),
            third.basic(),
        )?))
    }

    fn nary_operation(
        &mut self,
        at: &At,
        values: &[ConstructionValue],
    ) -> Result<Option<ConstructionValue>, AnalyzerError> {
        let values: Vec<BasicValue> = values.iter().map(|value| value.basic().clone()).collect();
        Ok(plain(BasicInterpreter.nary_operation(at, &values)?))
    }

    fn return_operation(
        &mut self,
        _at: &At,
        _value: &ConstructionValue,
        _expected: &ConstructionValue,
    ) -> Result<(), AnalyzerError> {
        Ok(())
    }

    fn merge(
        &mut self,
        first: &ConstructionValue,
        second: &ConstructionValue,
    ) -> ConstructionValue {
        let basic = BasicInterpreter.merge(first.basic(), second.basic());
        match (first, second) {
            (
                ConstructionValue::Uninitialized(first, _),
                ConstructionValue::Uninitialized(second, _),
            ) => ConstructionValue::Uninitialized(first | second, basic),
            (ConstructionValue::Lambda(first, _), ConstructionValue::Lambda(second, _))
                if first == second =>
            {
                ConstructionValue::Lambda(*first, basic)
            }
            (ConstructionValue::SuspendValue(_), ConstructionValue::SuspendValue(_)) => {
                ConstructionValue::SuspendValue(basic)
            }
            _ => ConstructionValue::Basic(basic),
        }
    }
}
