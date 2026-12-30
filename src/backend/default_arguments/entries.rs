//! The default-argument entry of a declaration: an ordinary function of the declaring file that
//! takes the declaration's whole frame and the omission masks, fills each omitted parameter from
//! its default, and then calls the declaration.
//!
//! The declaring file builds it without seeing any caller, so one entry serves every caller in
//! this file, another file of the module, or another module. Defaults run in declaration order in
//! the declaration's own frame, so a default reading an earlier parameter reads the value the call
//! supplied or the default already filled in.
//!
//! An entry evaluates a copy of each default. Every copied expression is recorded with the
//! checked expression it copies, so the facts a target froze per expression before this lowering
//! reach the copy too.

use crate::fir::{CallableId, ResolvedFunctionOverrideTarget};
use crate::fx_hash::HashMap;
use crate::ir::{
    Callee, ClassId, ExprId, FunId, IrBinOp, IrConst, IrConstructorTarget, IrExpr, IrFile,
    IrFunction,
};
use crate::types::{Ty, TypeName};

use super::masks::{mask_words, omission_bit};

/// How a declaration without a dispatch receiver is called directly, as its file places it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StaticForm {
    /// A function of the file.
    Local,
    /// A static member of the class it is lifted into.
    ClassStatic(TypeName),
}

/// How an entry reaches its declaration once the frame is filled.
#[derive(Clone, Copy)]
enum Forward {
    Static(StaticForm),
    /// Through the dispatch slot of `index` in `class`'s methods: filling the arguments does not
    /// decide which implementation runs.
    Virtual {
        class: ClassId,
        index: u32,
    },
    /// The member of a value class, which is final and takes the value itself as `this`.
    Direct,
}

/// The entries one file has built, each once.
#[derive(Default)]
pub(super) struct Entries {
    /// Each declaration an entry was asked for, with the entry and the static form it was built
    /// for, or `None` when the declaration has no entry this lowering can build.
    built: HashMap<FunId, Option<(FunId, Option<StaticForm>)>>,
    /// Each constructor an entry was asked for, by its class and its place among the class's
    /// constructors, with the target that reaches its entry, or `None` when it has none.
    constructors: HashMap<(ClassId, u32), Option<IrConstructorTarget>>,
    /// The bodies of the entries built since they were last taken, for their own call sites.
    new_bodies: Vec<ExprId>,
    /// Each checked expression a default was copied from, with its copy in an entry.
    clones: Vec<(ExprId, ExprId)>,
}

impl Entries {
    /// Build the entry of every declaration another file or module may call with arguments left
    /// out, whether or not a caller in this file does.
    pub(super) fn publish(&mut self, ir: &mut IrFile, exported: impl Fn(FunId) -> bool) {
        let published = (0..ir.functions.len())
            .map(|function| FunId::try_from(function).expect("too many functions"))
            .filter(|&function| {
                is_publishable(ir, function)
                    && (is_checked_callable(ir, function) || exported(function))
            })
            .collect::<Vec<_>>();
        for function in published {
            // A member is reached through its receiver, so its entry has no static form.
            let form = ir.functions[function as usize]
                .dispatch_receiver
                .is_none()
                .then(|| match ir.companion_blocks.declaring_class(function) {
                    Some(class) => StaticForm::ClassStatic(ir.classes[class as usize].fq_name_id()),
                    None => StaticForm::Local,
                });
            self.entry(ir, function, form);
        }
    }

    /// Build the entry of every checked constructor with defaults that another file may build an
    /// instance through, `constructible` says which, and record it by the constructor's
    /// class and ordinal. Such a constructor is never private, and its class is neither sealed nor an
    /// enum, so whoever may call it may call its entry.
    pub(super) fn publish_constructors(
        &mut self,
        ir: &mut IrFile,
        constructible: impl Fn(crate::fir::DeclarationId) -> bool,
    ) {
        let mut published = ir
            .checked_constructor_bodies
            .iter()
            .filter(|(&declaration, _)| constructible(declaration))
            .map(|(&declaration, body)| (declaration, body.class, body.ordinal))
            .collect::<Vec<_>>();
        published.sort_unstable_by_key(|&(declaration, _, _)| declaration.raw());
        for (_, class, ordinal) in published {
            let target = IrConstructorTarget {
                ordinal,
                access: crate::ir::IrConstructorAccess::Unrestricted,
            };
            if let Some(entry) = self.constructor_entry(ir, class, target) {
                ir.constructor_default_entries
                    .insert((class, ordinal), entry);
            }
        }
    }

    /// Build the default-argument entry of every constructor `exported` that declares defaults and
    /// record it by the constructor's class and ordinal, for the entry its export is called through.
    pub(super) fn publish_exported_constructors(
        &mut self,
        ir: &mut IrFile,
        exported: &[super::super::ExportedConstructor],
    ) {
        for constructor in exported {
            let ordinal = constructor
                .secondary
                .map_or(0, |secondary| secondary as u32 + 1);
            let target = IrConstructorTarget {
                ordinal,
                access: crate::ir::IrConstructorAccess::Unrestricted,
            };
            if let Some(entry) = self.constructor_entry(ir, constructor.class, target) {
                ir.constructor_default_entries
                    .insert((constructor.class, ordinal), entry);
            }
        }
    }

    /// The entry of `declaration`, built on first use. `form` is how a declaration without a
    /// dispatch receiver is called; a member is reached through its receiver instead.
    pub(super) fn entry(
        &mut self,
        ir: &mut IrFile,
        declaration: FunId,
        form: Option<StaticForm>,
    ) -> Option<FunId> {
        if let Some(built) = self.built.get(&declaration) {
            return built.and_then(|(entry, built_form)| (built_form == form).then_some(entry));
        }
        let built = forward(ir, declaration, form).map(|forward| {
            let entry = build(ir, declaration, forward, &mut self.clones);
            self.new_bodies.push(
                ir.functions[entry as usize]
                    .body
                    .expect("an entry has a body"),
            );
            (entry, form)
        });
        self.built.insert(declaration, built);
        built.map(|(entry, _)| entry)
    }

    /// The entry of the constructor of `class` that `target` selects, built on first use, as the
    /// constructor target that reaches it.
    pub(super) fn constructor_entry(
        &mut self,
        ir: &mut IrFile,
        class: ClassId,
        target: IrConstructorTarget,
    ) -> Option<IrConstructorTarget> {
        if let Some(&built) = self.constructors.get(&(class, target.ordinal)) {
            return built;
        }
        let built = super::constructor_entries::build(ir, class, target, &mut self.clones).map(
            |(entry, roots)| {
                self.new_bodies.extend(roots);
                entry
            },
        );
        self.constructors.insert((class, target.ordinal), built);
        built
    }

    pub(super) fn take_new_bodies(&mut self) -> Vec<ExprId> {
        std::mem::take(&mut self.new_bodies)
    }

    /// Each checked expression a default was copied from, with its copy, in the order copied.
    pub(super) fn clones(&self) -> &[(ExprId, ExprId)] {
        &self.clones
    }
}

/// Whether `function` is a declaration with defaults whose entry callers this file cannot see may
/// reach: a top-level function, or a member of a class another module can name, called by its
/// checked identity from another file of the module or by its dependency export from a later
/// module.
fn is_publishable(ir: &IrFile, function: FunId) -> bool {
    let declaration = &ir.functions[function as usize];
    let reachable = match declaration.dispatch_receiver {
        None => declaration.body.is_some(),
        // A member of a class the file does not declare is a dependency's member emitted as a
        // function of its receiver, which any module names by the class's own identity.
        Some(owner) => ir
            .class_id_by_name(owner)
            .is_none_or(|class| !ir.local_class_name_provenance.contains_key(&class)),
    };
    reachable && !ir.inline_only_fns.contains(&function) && declares_defaults(ir, function)
}

fn is_checked_callable(ir: &IrFile, function: FunId) -> bool {
    ir.checked_callable_functions
        .values()
        .any(|&candidate| candidate == function)
}

fn declares_defaults(ir: &IrFile, function: FunId) -> bool {
    ir.param_defaults(function)
        .is_some_and(|defaults| defaults.iter().any(Option::is_some))
}

/// Whether `declaration` publishes a default-argument entry, before any entry is built: the
/// predicate [`published_entry`] answers once it has been.
pub fn publishes_entry(ir: &IrFile, declaration: FunId) -> bool {
    is_publishable(ir, declaration)
}

/// The entry of `declaration` that callers this file cannot see reach, when it publishes one: the
/// entry of a top-level or member declaration with defaults, built whether or not this file
/// calls it.
pub fn published_entry(ir: &IrFile, declaration: FunId) -> Option<FunId> {
    // A constructor's exported construction entry carries no parameter defaults of its own; the
    // constructor's declaration owns them, and `super::construction_entries` linked its entry.
    (is_publishable(ir, declaration) || ir.construction_entries.contains_key(&declaration))
        .then(|| ir.default_entries.get(&declaration).copied())
        .flatten()
}

/// The identities other files of the module call `declaration`'s entry by: the declaration whose
/// defaults it evaluates. An `actual` declaration's entry is keyed by its `expect`, which is what
/// the callers selected; one whose defaults come from a dependency has no module identity. An
/// overriding member likewise leaves the provider identity to the member that owns those defaults.
pub fn published_identities(ir: &IrFile, declaration: FunId) -> Vec<CallableId> {
    let mut identities = match ir.inherited_param_default_provider(declaration) {
        // An overriding member forwards inherited defaults through the entry of the declaration
        // that owns them. Publishing this implementation under that same provider identity would
        // make multiple overrides compete for one module entry. An `actual` declaration, top-level
        // or member, overrides nothing: it retains the expect identity below, which is what the
        // callers selected.
        Some(ResolvedFunctionOverrideTarget::Module(provider))
            if overrides(ir, declaration, provider) =>
        {
            Vec::new()
        }
        Some(ResolvedFunctionOverrideTarget::Module(provider)) => vec![provider],
        Some(ResolvedFunctionOverrideTarget::External(_)) => Vec::new(),
        None => ir
            .checked_callable_functions
            .iter()
            .filter(|(_, &function)| function == declaration)
            .map(|(&callable, _)| callable)
            .collect(),
    };
    identities.sort_unstable_by_key(|callable| callable.raw());
    identities
}

/// Whether member `declaration` implements `provider` by an override edge: its own, one a subclass
/// records when `declaration` implements a supertype member it does not itself override, or the
/// edge of a delegation forwarder.
fn overrides(ir: &IrFile, declaration: FunId, provider: CallableId) -> bool {
    ir.function_overrides.values().flatten().any(|edge| {
        ir.edge_implements(edge, declaration)
            && edge.overridden == ResolvedFunctionOverrideTarget::Module(provider)
    })
}

/// How the entry of `declaration` reaches it, when this lowering can build one.
fn forward(ir: &IrFile, declaration: FunId, form: Option<StaticForm>) -> Option<Forward> {
    if ir.inline_only_fns.contains(&declaration)
        || ir.foreign_inline_templates.contains(&declaration)
        || !declares_defaults(ir, declaration)
    {
        return None;
    }
    let function = &ir.functions[declaration as usize];
    let Some(owner) = function.dispatch_receiver else {
        function.body?;
        return form.map(Forward::Static);
    };
    // A member of a class the file does not declare is a dependency's member emitted as a function
    // of its receiver: there is no slot to dispatch through, so the entry calls it directly.
    let Some(class) = ir.class_id_by_name(owner) else {
        function.body?;
        return Some(Forward::Direct);
    };
    let class_declaration = &ir.classes[class as usize];
    if class_declaration.is_value {
        function.body?;
        return Some(Forward::Direct);
    }
    // A member that is not one of its class's methods has no slot to dispatch through. A body
    // the unit emitted for it (a dependency member reached through a singleton) is called directly.
    let Some(index) = class_declaration
        .methods
        .iter()
        .position(|&method| method == declaration)
    else {
        function.body?;
        return Some(Forward::Direct);
    };
    Some(Forward::Virtual {
        class,
        index: u32::try_from(index).expect("too many methods"),
    })
}

fn build(
    ir: &mut IrFile,
    declaration: FunId,
    forward: Forward,
    clones: &mut Vec<(ExprId, ExprId)>,
) -> FunId {
    let function = &ir.functions[declaration as usize];
    let name = format!("{}$default", function.name);
    let parameters = function.params.clone();
    let result = function.ret;
    let receiver = function.dispatch_receiver.map(Ty::obj_name);
    let defaults = ir
        .param_defaults(declaration)
        .cloned()
        .expect("an entry is built only for a declaration with defaults");
    let first = usize::from(receiver.is_some());
    let fills = fills(ir, &defaults, first, parameters.len(), clones);
    let words = mask_words(parameters.len());

    let arguments = parameters
        .iter()
        .enumerate()
        .map(|(ordinal, &ty)| {
            read(
                ir,
                u32::try_from(first + ordinal).expect("too many parameters"),
                ty,
            )
        })
        .collect::<Vec<_>>();
    let this = receiver.map(|receiver| read(ir, 0, receiver));
    let type_arguments = ir.declared_type_arguments(declaration);
    let call = match forward {
        Forward::Static(StaticForm::Local) => IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: declaration,
                type_arguments,
            }),
            dispatch_receiver: None,
            args: arguments,
        },
        Forward::Static(StaticForm::ClassStatic(owner)) => IrExpr::Call {
            callee: Box::new(Callee::ClassStatic {
                owner,
                function: declaration,
            }),
            dispatch_receiver: None,
            args: arguments,
        },
        Forward::Direct => IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: declaration,
                type_arguments,
            }),
            dispatch_receiver: this,
            args: arguments,
        },
        Forward::Virtual { class, index } => IrExpr::MethodCall {
            class,
            index,
            receiver: this.expect("a member entry takes its receiver"),
            args: arguments.into_iter().map(Some).collect(),
            type_arguments,
        },
    };
    let call = ir.add_expr(call);
    ir.set_logical_type(call, result);
    // A function body returns its result explicitly; a `Unit` one ends after the call.
    let last = match result {
        Ty::Unit => call,
        _ => ir.add_expr(IrExpr::Return(Some(call))),
    };
    let mut stmts = fills;
    stmts.push(last);
    let body = ir.add_expr(IrExpr::Block { stmts, value: None });
    let entry = ir.add_fun(IrFunction {
        name,
        params: receiver
            .into_iter()
            .chain(parameters)
            .chain(std::iter::repeat_n(Ty::Int, words))
            .collect(),
        ret: result,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    // The entry's frame names the type parameters its declaration declares, so it declares them
    // too. A declaration with no signature record declares none, and its entry needs no record.
    if let Some(declared) = ir.signatures.get(&declaration) {
        let mut signature = declared.clone();
        signature.params = ir.functions[entry as usize].params.clone();
        ir.signatures.insert(entry, signature);
    }
    // A parameter the declaration receives as a shared cell is received as the same cell here,
    // and forwarded to it as one.
    let cells = ir
        .shared_capture_parameters
        .iter()
        .filter(|((function, _), _)| *function == declaration)
        .map(|((_, parameter), ty)| (*parameter, *ty))
        .collect::<Vec<_>>();
    for (parameter, ty) in cells {
        ir.shared_capture_parameters.insert(
            (
                entry,
                parameter + u32::try_from(first).expect("too many parameters"),
            ),
            ty,
        );
    }
    // The entry of a suspend function is itself one, as kotlinc's suspend `$default` is: it
    // forwards its caller's continuation to the declaration it calls.
    if ir.suspend_funs.contains(&declaration) {
        ir.suspend_funs.push(entry);
    }
    // Compiler-generated: no source declaration of its own, and no public name.
    ir.synthetic_methods.insert(entry);
    ir.default_entries.insert(declaration, entry);
    entry
}

/// The guarded fill of each of `parameters` parameters that has a default, in declaration order,
/// for an entry whose frame puts parameter `k` at value `first + k` and its mask words right after
/// the last parameter. Each fill evaluates a copy of the default, recorded in `clones`, whose own
/// locals move above the mask words.
pub(super) fn fills(
    ir: &mut IrFile,
    defaults: &[Option<ExprId>],
    first: usize,
    parameters: usize,
    clones: &mut Vec<(ExprId, ExprId)>,
) -> Vec<ExprId> {
    let frame = first + parameters;
    let frame_end = u32::try_from(frame).expect("too many parameters");
    let shift = u32::try_from(mask_words(parameters)).expect("too many mask words");
    let mut fills = Vec::new();
    for (ordinal, default) in defaults.iter().enumerate() {
        let Some(default) = *default else { continue };
        let (value, copied) = crate::ir::clone_expression_dag(ir, default);
        let mut copied = copied.into_iter().collect::<Vec<_>>();
        copied.sort_unstable();
        clones.extend(copied);
        // The default's own locals move above the mask parameters.
        crate::ir::shift_value_indices(ir, value, frame_end, shift);
        let mask_slot = u32::try_from(frame + ordinal / 32).expect("too many parameters");
        let mask = read(ir, mask_slot, Ty::Int);
        let bit = ir.add_expr(IrExpr::Const(IrConst::Int(omission_bit(ordinal))));
        let masked = ir.add_arithmetic(IrBinOp::BitAnd, mask, bit, Ty::Int);
        let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let omitted = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Ne, masked, zero));
        let fill = ir.add_expr(IrExpr::SetValue {
            var: u32::try_from(first + ordinal).expect("too many parameters"),
            value,
        });
        let guarded = ir.add_expr(IrExpr::When {
            branches: vec![(Some(omitted), fill)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        ir.set_logical_type(guarded, Ty::Unit);
        fills.push(guarded);
    }
    fills
}

pub(super) fn read(ir: &mut IrFile, slot: u32, ty: Ty) -> ExprId {
    let read = ir.add_expr(IrExpr::GetValue(slot));
    ir.set_logical_type(read, ty);
    read
}
