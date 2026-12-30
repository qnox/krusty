//! The methods of a copy that inline the lambdas its constructor was passed: kotlinc's
//! `AnonymousObjectTransformer.inlineMethodAndUpdateGlobalResult`, a `MethodInliner` over each
//! method of the original with the lambdas as its functional arguments.
//!
//! The original reads a lambda from the field its constructor kept it in (`aload 0; getfield
//! $block`) and calls `invoke` on it. The copy has no such field: the read goes, and each `invoke`
//! becomes the lambda's body, whose captured values are read from the copy's own fields
//! (`$x$inlined`) where the lambda read its captured parameters. The method keeps its own returns,
//! its parameter checks and its variable names; only the lambdas' locals are added above its own.

use crate::fx_hash::HashMap;

use crate::jvm::bytecode_passes::fix_stack::fix_stack;
use crate::jvm::bytecode_passes::insn_list::EditableMethod;
use crate::jvm::class_node::ClassNode;
use crate::jvm::classfile::ACC_STATIC;
use crate::jvm::method_node::{Category, Insn, MethodNode, Node};
use crate::jvm::source_map::{LineCopier, SourceMap};

use super::super::class_roles::RegeneratedClass;
use super::super::lambda_expansion::{self, Lambda, SourceLines};
use super::super::{functional_arguments, object_regeneration, preparation, returns, try_blocks};
use super::super::{Binding, ClassRoles, InlineError, Parameter, Parameters};
use super::constructor::{self, DeclaredCapture};
use super::{CopiedLines, NestedObjects, RegenerationError};

const ALOAD: u8 = 0x19;
const GETFIELD: u8 = 0xb4;

/// A lambda a copy inlines, from the field of the original that held it.
pub(super) struct FieldLambda<'a> {
    /// The original's field for the lambda.
    pub field: String,
    pub lambda: &'a Lambda,
    /// The copy's fields for the lambda's captured values, as `(name, descriptor)`.
    pub captured: Vec<(String, String)>,
}

/// Whether `method` reads the field of one of `lambdas`.
pub(super) fn reads_lambda(method: &MethodNode, lambdas: &[FieldLambda<'_>]) -> bool {
    method.instructions().any(|insn| {
        matches!(insn, Insn::Field { op: GETFIELD, name, .. }
            if lambdas.iter().any(|lambda| lambda.field == *name))
    })
}

/// Whether a method of the anonymous object `class`, constructed through `constructor_desc` with
/// one of a call's lambdas as each argument at `arguments`, keeps that lambda as a value once a copy
/// of it inlines the lambda: [`functional_arguments::keeps_lambda_through_objects`] over each
/// method that reads the lambda's field, as [`inline_into`] prepares it. `enclosing` holds the
/// objects whose methods construct this one, outermost first.
///
/// A class this cannot plan (no class file, a constructor this shape does not split) is no such
/// fact: its regeneration reports why it cannot be copied.
pub(in crate::jvm::inliner) fn keeps_passed_lambda_as_value(
    class: &str,
    constructor_desc: &str,
    arguments: &[usize],
    classes: &dyn ClassRoles,
    enclosing: &[&str],
) -> Result<bool, InlineError> {
    let Some(original) = classes
        .class_file(class)
        .and_then(|bytes| ClassNode::read(&bytes).ok())
    else {
        return Ok(false);
    };
    let Ok((constructor, methods)) = super::split_constructor(&original) else {
        return Ok(false);
    };
    let Some(code) = constructor
        .code
        .as_ref()
        .filter(|_| constructor.desc == constructor_desc)
    else {
        return Ok(false);
    };
    let declared: Vec<DeclaredCapture<'_>> = original
        .fields
        .iter()
        .filter(|field| super::is_captured_field_name(&field.name))
        .map(|field| DeclaredCapture {
            name: &field.name,
            desc: &field.desc,
        })
        .collect();
    let Ok(plan) = constructor::extract(code, class, &declared, constructor_desc) else {
        return Ok(false);
    };
    let Some(fields) = arguments
        .iter()
        .map(|&argument| plan.field_of_argument(constructor_desc, argument))
        .collect::<Option<Vec<&str>>>()
    else {
        return Ok(false);
    };
    let mut enclosing = enclosing.to_vec();
    enclosing.push(class);
    for method in methods {
        let Some(code) = &method.code else { continue };
        let reads = code.instructions().any(|insn| {
            matches!(insn, Insn::Field { op: GETFIELD, name, .. } if fields.contains(&name.as_str()))
        });
        if !reads {
            continue;
        }
        let parameters = own_parameters(code, fields.len()).map_err(InlineError::Regeneration)?;
        let node =
            prepared_body(code, class, &fields, &parameters).map_err(InlineError::Regeneration)?;
        if functional_arguments::keeps_lambda_through_objects(
            &node,
            &parameters,
            classes,
            &enclosing,
        )? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `method` of `owner` as the inliner analyzes it with `fields`' lambdas bound in `parameters`:
/// each read of one of the fields is a load of the lambda's slot, and the body is preprocessed as
/// any inlined body is.
fn prepared_body(
    method: &MethodNode,
    owner: &str,
    fields: &[&str],
    parameters: &Parameters,
) -> Result<MethodNode, RegenerationError> {
    let inlining = |error: InlineError| RegenerationError::Inlining(Box::new(error));
    let mut node = method.clone();
    preparation::add_captured_parameters(&mut node, parameters);
    replace_lambda_reads(&mut node, owner, fields, parameters.real_size())?;
    try_blocks::move_try_starts_to_their_first_instruction(&mut node).map_err(inlining)?;
    let mut node = super::super::preprocess_node_before_inline(
        node,
        parameters,
        super::super::InlinedBody::Callee,
    )
    .map_err(inlining)?;
    preparation::remove_fake_variable_initializations(&mut node);
    returns::normalize_local_returns(&mut node).map_err(inlining)?;
    Ok(node)
}

/// `method` of the copy `owner`, its types already renamed, with every `invoke` of one of `lambdas`
/// replaced by the lambda's body. Its own lines are mapped through `lines`; the lambdas' lines are
/// lines of the caller, resolved through `caller` and mapped into the copy's map. `for_inline` says
/// whether `method` is a `$$forInline` copy: only its machine takes the suspension points a suspend
/// lambda brings, so a suspend lambda invoked anywhere else cannot be inlined. A method that only
/// passes the lambda on to an object it constructs regenerates that object instead, which answers
/// for its own methods.
pub(super) fn inline_into(
    method: &MethodNode,
    owner: &str,
    role: MethodRole,
    lambdas: &[FieldLambda<'_>],
    lines: &mut CopiedLines,
    caller: &SourceMap,
    objects: &mut NestedObjects<'_, '_>,
) -> Result<Inlined, RegenerationError> {
    let inlining = |error: InlineError| RegenerationError::Inlining(Box::new(error));
    let (parameters, placed) = method_parameters(method, owner, lambdas)?;
    let fields: Vec<&str> = lambdas.iter().map(|lambda| lambda.field.as_str()).collect();
    let mut node = prepared_body(method, owner, &fields, &parameters)?;
    let classes = WithOwnCopy {
        classes: objects.regeneration.classes,
        copy: owner,
    };
    let constructors =
        object_regeneration::regenerate_objects(&mut node, &parameters, &placed, &classes, objects)
            .map_err(inlining)?;
    let invokes = functional_arguments::mark_places(&mut node, &parameters, &constructors)
        .map_err(inlining)?;
    if !role.for_inline
        && invokes.iter().any(|invoke| {
            matches!(invoke, functional_arguments::InvokeTarget::Lambda(lambda)
                if lambdas.get(*lambda).is_some_and(|it| it.lambda.suspend))
        })
    {
        return Err(RegenerationError::Unsupported(
            "a suspend lambda invoked in a method without a $$forInline copy",
        ));
    }
    object_regeneration::complete_constructor_calls(&mut node, constructors).map_err(inlining)?;
    let context = lambda_expansion::Context {
        parameters: &parameters,
        lambdas: &placed,
        inline_only: false,
        inline_markers: true,
        keep_unmarked: role.keep_unmarked,
        in_inline_function: role.in_inline_function,
    };
    let mut method_lines = MethodLines {
        lines,
        caller,
        own: HashMap::default(),
        lambda: LineCopier::default(),
        failed: None,
    };
    let lambda_expansion::Expanded {
        node,
        lambda_blocks,
        unmarked,
    } = lambda_expansion::expand(&node, &context, invokes, &mut method_lines, None)
        .map_err(inlining)?;
    if let Some(error) = method_lines.failed {
        return Err(error);
    }
    let finish = |mut node: MethodNode| -> Result<MethodNode, RegenerationError> {
        super::super::try_blocks::order_around_finally_blocks(&mut node, lambda_blocks);
        let mut node = parameters.remap(&node, 0).map_err(inlining)?;
        // The captured values were parameters only while the lambdas were placed.
        node.desc = method.desc.clone();
        node.max_locals = node.locals_top().max(parameters.real_size());
        // The class writer's FixStack: the stack each lambda was inlined over is saved around it,
        // in locals above every one the method uses.
        let mut editable = EditableMethod::new(node);
        fix_stack(&mut editable, owner).map_err(RegenerationError::FixStack)?;
        Ok(editable.finish())
    };
    Ok(Inlined {
        unmarked: unmarked.map(&finish).transpose()?,
        node: finish(node)?,
    })
}

/// What a method of a copy is, for the inlining of its lambdas.
#[derive(Clone, Copy)]
pub(super) struct MethodRole {
    /// The method is a `$$forInline` copy: only its machine takes the suspension points a suspend
    /// lambda brings.
    pub for_inline: bool,
    /// The same body is kept without the suspend markers around the invokes of function values
    /// the call does not inline.
    pub keep_unmarked: bool,
    /// The call that regenerates the copy is written in an inline function's own scope.
    pub in_inline_function: bool,
}

/// A method with its lambdas inlined.
pub(super) struct Inlined {
    pub node: MethodNode,
    /// The same body without the suspend markers around the invokes of function values the call
    /// does not inline, when asked for.
    pub unmarked: Option<MethodNode>,
}

/// The method's own parameters (`this` first), which stay where they are, then one slot per lambda
/// and the lambdas' captured values, which live in the copy's fields; and the lambdas with their
/// captured values placed there.
fn method_parameters(
    method: &MethodNode,
    owner: &str,
    lambdas: &[FieldLambda<'_>],
) -> Result<(Parameters, Vec<Lambda>), RegenerationError> {
    let Parameters {
        parameters: own,
        mut captured,
        ..
    } = own_parameters(method, lambdas.len())?;
    let mut placed = Vec::with_capacity(lambdas.len());
    for lambda in lambdas {
        let start = captured.len();
        for (name, desc) in &lambda.captured {
            captured.push(Parameter {
                category: Category::of_descriptor(desc),
                binding: Binding::Field {
                    owner: owner.to_string(),
                    name: name.clone(),
                    desc: desc.clone(),
                },
            });
        }
        placed.push(Lambda {
            captured: start..captured.len(),
            ..lambda.lambda.clone()
        });
    }
    Ok((
        Parameters {
            parameters: own,
            captured,
            capture_owners: Vec::new(),
            non_inline_suspend: Vec::new(),
        },
        placed,
    ))
}

/// The classes a method of the copy names, the copy among the regenerated ones: a method that
/// constructs the object anew (a suspend lambda's `invoke` or `create`) passes it the lambdas it
/// was passed, and that construction is the copy's own, already regenerated (kotlinc's
/// `isAlreadyRegenerated`), taking the lambdas' captured values in their place.
struct WithOwnCopy<'a> {
    classes: &'a dyn ClassRoles,
    copy: &'a str,
}

impl ClassRoles for WithOwnCopy<'_> {
    fn regenerated_class(&self, internal: &str) -> Option<RegeneratedClass> {
        if internal == self.copy {
            return Some(RegeneratedClass::AnonymousObject);
        }
        self.classes.regenerated_class(internal)
    }

    fn is_when_mappings(&self, internal: &str) -> bool {
        self.classes.is_when_mappings(internal)
    }

    fn class_file(&self, internal: &str) -> Option<Vec<u8>> {
        self.classes.class_file(internal)
    }

    fn is_spelled_as_sam_wrapper(&self, internal: &str) -> bool {
        self.classes.is_spelled_as_sam_wrapper(internal)
    }
}

/// The method's own parameters, with the receiver first for instance methods, then one slot for
/// each of `lambdas` lambdas.
fn own_parameters(method: &MethodNode, lambdas: usize) -> Result<Parameters, RegenerationError> {
    let malformed = RegenerationError::Unsupported("a malformed method descriptor");
    let arguments =
        crate::jvm::bytecode_passes::descriptors::argument_types(&method.desc).ok_or(malformed)?;
    let receiver = (method.access & ACC_STATIC == 0).then_some(Category::Reference);
    let parameters = receiver
        .into_iter()
        .chain(arguments.iter().map(|ty| Category::of_descriptor(ty)))
        .map(|category| Parameter {
            category,
            binding: Binding::Temporary,
        })
        .collect();
    let captured = (0..lambdas)
        .map(|lambda| Parameter {
            category: Category::Reference,
            binding: Binding::Lambda(lambda),
        })
        .collect();
    Ok(Parameters {
        parameters,
        captured,
        capture_owners: Vec::new(),
        non_inline_suspend: Vec::new(),
    })
}

/// Turn each read of a lambda's field (`aload 0; getfield`) into a load of the slot the lambda
/// takes among the method's captured parameters, which the analysis follows to its `invoke`s.
fn replace_lambda_reads(
    node: &mut MethodNode,
    owner: &str,
    fields: &[&str],
    first_captured: u16,
) -> Result<(), RegenerationError> {
    let mut at = 0;
    while at < node.nodes.len() {
        let Node::Insn(Insn::Field {
            op: GETFIELD,
            owner: field_owner,
            name,
            ..
        }) = &node.nodes[at]
        else {
            at += 1;
            continue;
        };
        let Some(lambda) = fields.iter().position(|field| *field == name) else {
            at += 1;
            continue;
        };
        let from_this = at > 0
            && matches!(
                node.nodes[at - 1],
                Node::Insn(Insn::Var { op: ALOAD, slot: 0 })
            );
        if field_owner != owner || !from_this {
            return Err(RegenerationError::Unsupported(
                "a lambda's field read other than from this",
            ));
        }
        node.nodes[at - 1] = Node::Insn(Insn::Var {
            op: ALOAD,
            slot: first_captured + lambda as u16,
        });
        node.nodes.remove(at);
    }
    Ok(())
}

/// The lines of one method of the copy (one `SourceMapCopier` for its own lines, one for the
/// lambdas'): each line maps once and keeps that mapping.
struct MethodLines<'a> {
    lines: &'a mut CopiedLines,
    caller: &'a SourceMap,
    own: HashMap<u16, u16>,
    lambda: LineCopier,
    failed: Option<RegenerationError>,
}

impl SourceLines for MethodLines<'_> {
    fn map(&mut self, line: u16) -> Option<u16> {
        if let Some(&known) = self.own.get(&line) {
            return Some(known);
        }
        match self.lines.map(line) {
            Ok(to) => {
                self.own.insert(line, to);
                Some(to)
            }
            Err(error) => {
                self.failed.get_or_insert(error);
                None
            }
        }
    }

    fn synthetic(&mut self) -> Option<u16> {
        None
    }

    fn call_site(&self) -> Option<u16> {
        None
    }

    fn lambda(&mut self, line: u16) -> Option<u16> {
        let mapped = self
            .lambda
            .map(&mut self.lines.map, self.caller, line)
            .and_then(|to| u16::try_from(to).ok());
        match mapped {
            Some(to) => Some(to),
            None => {
                self.failed.get_or_insert(RegenerationError::Unsupported(
                    "a lambda line the caller's source map does not cover",
                ));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::bytecode_passes::opcodes::ARETURN;

    struct NoClasses;

    impl ClassRoles for NoClasses {
        fn regenerated_class(&self, _: &str) -> Option<RegeneratedClass> {
            None
        }
    }

    #[test]
    fn a_static_method_returning_its_captured_callback_keeps_the_value() {
        let mut method = MethodNode::new(
            ACC_STATIC,
            "read",
            "(LOwner;)Lkotlin/jvm/functions/Function1;",
        );
        method.max_locals = 1;
        method.max_stack = 1;
        method.nodes = vec![
            Node::Insn(Insn::Var { op: ALOAD, slot: 0 }),
            Node::Insn(Insn::Field {
                op: GETFIELD,
                owner: "Owner".to_owned().into(),
                name: "callback".to_owned().into(),
                desc: "Lkotlin/jvm/functions/Function1;".to_owned().into(),
            }),
            Node::Insn(Insn::Op(ARETURN)),
        ];
        let parameters = own_parameters(&method, 1).expect("a static entry and one capture");
        assert_eq!(parameters.real_size(), 1);
        let method = prepared_body(&method, "Owner", &["callback"], &parameters)
            .expect("the callback read becomes a load of the captured parameter");
        assert_eq!(
            functional_arguments::keeps_lambda_through_objects(
                &method,
                &parameters,
                &NoClasses,
                &[]
            ),
            Ok(true)
        );
    }
}
