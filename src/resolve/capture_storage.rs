//! How a captured binding is REPRESENTED, and the write analysis that decides it.
//!
//! A closure that only reads a binding can be handed a copy of its value. One that writes it — or
//! that shares it with something else that writes it — cannot: every closure and the enclosing
//! frame have to see the same storage, so the binding becomes one mutable cell and every capture
//! of it carries that cell. Kotlin makes this invisible, and getting it wrong is invisible too
//! until the program runs: a copy answers with a stale value, and a cell handed where a value is
//! expected is a pointer read as an `Int`. A `var` declared by an enclosing function is a cell as
//! soon as a closure captures it, as kotlinc's `SharedVariablesLowering` makes it, even when
//! nothing writes it after the capture.
//!
//! Deciding it is one rule over five facts about the binding ([`CapturedBinding`]) plus the
//! question the rest of this module answers: does anything in the body being checked, or in any
//! anonymous body nested inside it, WRITE this name? That question is asked of the AST rather than
//! of resolved types, because the answer has to be known before the capture list exists.
//!
//! The inventory of expressions a class body can evaluate ([`class_capture_expressions`]) is shared
//! by read and write discovery on purpose: a body form left out of it records immutable or missing
//! storage, and checked FIR is then unable to represent the source capture at all.

use super::*;
use crate::types::TyKind;

/// What the checker knows about a binding when it decides how a capture of it is represented.
///
/// Named fields rather than positional arguments: four of the five are booleans, and swapping two
/// of them is a silent miscompile rather than a type error.
#[derive(Clone, Copy, Debug)]
pub(super) struct CapturedBinding {
    /// A local DELEGATED property. It reads and writes through an immutable storage object, so a
    /// capture of it captures that object and never a cell, however mutable the property is.
    pub(super) delegated: bool,
    /// Declared `var`. A `val` can always be copied.
    pub(super) mutable: bool,
    /// The binding is ALREADY one shared cell: it is a capture field of an enclosing local or
    /// anonymous classifier, declared as a cell when that classifier's captures were planned.
    pub(super) already_shared: bool,
    /// Something in the body being checked writes the name.
    pub(super) written_here: bool,
    /// A `var` or `lateinit var` local declared in source. kotlinc's `SharedVariablesLowering`
    /// makes every such local a closure captures one shared cell, whether or not anything writes
    /// it after the capture. A loop variable or a setter's `field` is mutable but not one.
    pub(super) source_var: bool,
}

impl CapturedBinding {
    /// Is a capture of this binding represented by one shared cell rather than copied by value?
    ///
    /// `already_shared` is the part a body cannot work out for itself, and leaving it out is the
    /// defect this contract exists to prevent: the write that made the binding shared happened in
    /// an ENCLOSING callable, so the reassignment sets of the body being checked are empty and say
    /// nothing about it. A capture that is already a cell stays one however many callables it
    /// crosses.
    pub(super) fn is_shared_cell(self) -> bool {
        !self.delegated
            && self.mutable
            && (self.already_shared || self.written_here || self.source_var)
    }
}

/// Value-namespace declarations owned by an anonymous body.
///
/// Member function names are deliberately absent. An enclosing callable value has the earlier
/// lexical-value rung in call syntax, so `encode(value)` inside an anonymous member also named
/// `encode` must capture and invoke the enclosing value.
pub(super) fn anonymous_body_bound_value_names(
    file: &File,
    declaration: DeclId,
) -> crate::fx_hash::HashSet<String> {
    let mut names = crate::fx_hash::HashSet::default();
    let Decl::Class(class) = file.decl(declaration) else {
        return names;
    };
    names.extend(class.props.iter().map(|property| property.name.clone()));
    names.extend(
        class
            .body_props
            .iter()
            .map(|property| property.name.clone()),
    );
    for method in &class.methods {
        names.extend(method.params.iter().map(|parameter| parameter.name.clone()));
    }
    names
}

pub(super) fn expression_writes_name(file: &File, expression: ExprId, name: &str) -> bool {
    // A postfix/prefix increment may be the trailing expression of a lambda. In that shape the
    // parent block exposes the `Expr::IncDec` itself rather than a `Stmt::IncDec`, so inspecting only
    // child statements loses the write and incorrectly freezes an anonymous-class capture as a
    // synthetic `val` field. The target identity is still lexical here; member/index increments use
    // their own target forms and must not make an unrelated same-spelled local mutable.
    if matches!(
        file.expr(expression),
        Expr::IncDec { target, .. }
            if matches!(file.expr(*target), Expr::Name(target_name) if target_name == name)
    ) {
        return true;
    }
    let mut child_expressions = Vec::new();
    let mut child_statements = Vec::new();
    file.any_child_expr(
        expression,
        &mut |child| {
            child_expressions.push(child);
            false
        },
        &mut |statement| {
            child_statements.push(statement);
            false
        },
    );
    if child_statements.iter().any(|statement| {
        matches!(
            file.stmt(*statement),
            Stmt::Assign { name: target, .. } | Stmt::IncDec { name: target, .. }
                if target == name
        )
    }) {
        return true;
    }
    child_expressions
        .into_iter()
        .any(|child| expression_writes_name(file, child, name))
        || child_statements.into_iter().any(|statement| {
            let mut expressions = Vec::new();
            file.any_child_stmt(statement, &mut |child| {
                expressions.push(child);
                false
            });
            expressions
                .into_iter()
                .any(|child| expression_writes_name(file, child, name))
        })
}

/// Every expression a class body can evaluate while observing an enclosing lexical capture. Read
/// and write discovery must share this inventory; omitting a body form records immutable or missing
/// storage and leaves checked FIR unable to represent the source capture.
pub(super) fn class_capture_expressions(class: &ClassDecl) -> Vec<ExprId> {
    let mut expressions = class
        .methods
        .iter()
        .filter_map(|method| fun_body_expr(&method.body))
        .chain(class.body_props.iter().filter_map(|property| property.init))
        .chain(
            class
                .body_props
                .iter()
                .filter_map(|property| property.delegate),
        )
        .chain(
            class
                .body_props
                .iter()
                .filter_map(|property| property.getter.as_ref().and_then(fun_body_expr)),
        )
        .chain(class.body_props.iter().filter_map(|property| {
            property
                .setter
                .as_ref()
                .and_then(|setter| setter.body.as_ref())
                .and_then(fun_body_expr)
        }))
        .chain(class.base_args.iter().copied())
        .chain(class.props.iter().filter_map(|property| property.default))
        .chain(class.methods.iter().flat_map(|method| {
            method
                .params
                .iter()
                .filter_map(|parameter| parameter.default)
        }))
        .chain(class.init_order.iter().filter_map(|step| match step {
            ClassInit::Block(body) => Some(*body),
            ClassInit::PropInit(_) => None,
        }))
        .collect::<Vec<_>>();
    for constructor in &class.secondary_ctors {
        expressions.extend(constructor.body);
        expressions.extend(
            constructor
                .params
                .iter()
                .filter_map(|parameter| parameter.default),
        );
        expressions.extend(match &constructor.delegation {
            CtorDelegation::None => &[][..],
            CtorDelegation::This(call) | CtorDelegation::Super(call) => call.args.as_slice(),
        });
    }
    expressions
}

/// Statement-position local classifiers evaluate interface-delegate values in their constructor
/// context, so those values participate in outer capture and mutation analysis. Anonymous objects
/// evaluate the same syntax at their lexical construction expression and carry it as explicit FIR;
/// their ordinary body-capture inventory deliberately uses [`class_capture_expressions`] instead.
pub(super) fn local_class_capture_expressions(class: &ClassDecl) -> Vec<ExprId> {
    let mut expressions = class_capture_expressions(class);
    expressions.extend(
        class
            .interface_delegations
            .iter()
            .map(|delegation| delegation.value),
    );
    expressions
}

/// Early storage discovery sees candidate closure dependencies before contextual checking. Final
/// publication admits a retained closure only from the checker's expression decision and type.
#[derive(Clone, Copy)]
pub(super) enum ConstructorArgumentUses<'a> {
    Candidates,
    Checked {
        expressions: &'a HashMap<ExprId, ExprLowering>,
        types: &'a [Ty],
        delegations: &'a HashMap<DeclId, ResolvedCtorDelegation>,
    },
}

impl ConstructorArgumentUses<'_> {
    /// Candidate discovery cannot decide whether an omitted lambda parameter list binds `it`.
    /// Only the selected lambda expression and its checked function shape can hide that outer name.
    pub(super) fn binds_implicit_lambda_parameter(self, file: &File, expression: ExprId) -> bool {
        let Self::Checked {
            expressions, types, ..
        } = self
        else {
            return false;
        };
        if !matches!(expressions.get(&expression), Some(ExprLowering::Lambda(_))) {
            return false;
        }
        let signature = match types.get(expression.0 as usize).map(|ty| ty.kind()) {
            Some(TyKind::Fun(signature)) => Some(signature),
            _ => None,
        };
        super::context_capture::lambda_binds_implicit_it(file, expression, signature)
    }

    fn retains_closure(self, file: &File, declaration: DeclId, expression: ExprId) -> bool {
        match self {
            Self::Candidates => matches!(file.expr(expression), Expr::Lambda { .. }),
            Self::Checked {
                expressions,
                types,
                delegations,
            } => {
                matches!(expressions.get(&expression), Some(ExprLowering::Lambda(_)))
                    && types
                        .get(expression.0 as usize)
                        .is_some_and(|ty| *ty != Ty::Error && !ty.mentions_error())
                    && selected_vararg_super_argument(file, declaration, expression, delegations)
            }
        }
    }
}

/// The existing forward record represents one whole superclass parameter. A vararg groups
/// multiple source contributions, so its closure still needs constructor-prefix capture transport
/// until that packed array can be forwarded as one value.
fn selected_vararg_super_argument(
    file: &File,
    declaration: DeclId,
    expression: ExprId,
    delegations: &HashMap<DeclId, ResolvedCtorDelegation>,
) -> bool {
    let Some(selected) = delegations.get(&declaration) else {
        return false;
    };
    let Some(vararg) = selected.vararg else {
        return false;
    };
    let Decl::Class(class) = file.decl(declaration) else {
        return false;
    };
    class.base_args.len() == selected.argument_slots.len()
        && class
            .base_args
            .iter()
            .zip(&selected.argument_slots)
            .any(|(argument, slot)| {
                *slot == vararg && peel_super_type_operators(file, *argument) == expression
            })
}

pub(super) fn anonymous_body_expressions(
    file: &File,
    declaration: DeclId,
    constructor_uses: ConstructorArgumentUses<'_>,
) -> Vec<ExprId> {
    let Decl::Class(class) = file.decl(declaration) else {
        return Vec::new();
    };
    // A non-constant super-constructor argument is evaluated at the construction site and forwarded.
    // Bare names and retained closures stay in the anonymous constructor. Dependencies inside a
    // forwarded expression belong to the construction site instead.
    let forwarded = class
        .base_args
        .iter()
        .copied()
        .collect::<crate::fx_hash::HashSet<_>>();
    let mut expressions = class_capture_expressions(class)
        .into_iter()
        .filter(|expression| !forwarded.contains(expression))
        .collect::<Vec<_>>();
    for argument in &class.base_args {
        if let Some(observed) =
            anonymous_super_argument_constructor_use(file, declaration, *argument, constructor_uses)
        {
            expressions.push(observed);
        }
    }
    expressions
}

/// The subexpression of an anonymous super-constructor argument that the anonymous constructor
/// itself still evaluates. A bare name or retained closure stays. Other expressions are forwarded
/// from the construction site, so their dependencies are not uses of the anonymous class.
pub(super) fn anonymous_super_argument_constructor_use(
    file: &File,
    declaration: DeclId,
    expression: ExprId,
    constructor_uses: ConstructorArgumentUses<'_>,
) -> Option<ExprId> {
    let expression = peel_super_type_operators(file, expression);
    match file.expr(expression) {
        Expr::Name(_) => Some(expression),
        _ if constructor_uses.retains_closure(file, declaration, expression) => Some(expression),
        _ => None,
    }
}

pub(super) fn anonymous_body_writes_name(
    file: &File,
    declaration: DeclId,
    name: &str,
    constructor_uses: ConstructorArgumentUses<'_>,
) -> bool {
    anonymous_body_expressions(file, declaration, constructor_uses)
        .into_iter()
        .any(|expression| expression_writes_name(file, expression, name))
}

pub(super) fn anonymous_descendants(
    declaration: DeclId,
    lexical_scope: &AnonymousLexicalClassScope,
) -> impl Iterator<Item = DeclId> + '_ {
    std::iter::once(declaration).chain(lexical_scope.owners.keys().copied().filter(
        move |candidate| {
            *candidate != declaration
                && lexical_scope
                    .declaration_chain(*candidate)
                    .into_iter()
                    .skip(1)
                    .any(|owner| owner == declaration)
        },
    ))
}

fn anonymous_body_uses_name(
    file: &File,
    declaration: DeclId,
    name: &str,
    ty: Ty,
    constructor_uses: ConstructorArgumentUses<'_>,
    drops_name_reads: bool,
) -> bool {
    let Decl::Class(class) = file.decl(declaration) else {
        return false;
    };
    let base_arguments = class
        .base_args
        .iter()
        .filter_map(|argument| {
            anonymous_super_argument_constructor_use(file, declaration, *argument, constructor_uses)
        })
        .collect::<Vec<_>>();
    capture_analysis::anonymous_class_uses_name(
        file,
        class,
        &base_arguments,
        name,
        matches!(ty.kind(), TyKind::Fun(signature) if signature.has_receiver),
        constructor_uses,
        drops_name_reads,
    )
}

pub(super) fn anonymous_descendant_uses_name(
    file: &File,
    declaration: DeclId,
    mut descendants: impl Iterator<Item = DeclId>,
    name: &str,
    ty: Ty,
    function_local: bool,
    constructor_uses: ConstructorArgumentUses<'_>,
    drops_name_reads: bool,
) -> bool {
    descendants.any(|candidate| {
        enclosing_value_visible_beside_member(file, candidate, name, function_local)
            && (anonymous_body_uses_name(
                file,
                candidate,
                name,
                ty,
                constructor_uses,
                drops_name_reads,
            ) || candidate != declaration
                && matches!(file.decl(candidate), Decl::Class(class) if class
                        .interface_delegations
                        .iter()
                        .any(|delegation| file.expr_uses_name_deep(delegation.value, name))))
    })
}

/// Whether `name` still denotes an enclosing value inside `declaration`.
///
/// A same-named member hides a top-level or class property, except when the member's own
/// initializer reads that value (`val x = x`). A function local or parameter keeps the
/// unqualified spelling through the member, its getter, and assignments (`objects/flist.kt`).
/// `this.name` is a member access and is not a use of the local.
pub(super) fn enclosing_value_visible_beside_member(
    file: &File,
    declaration: DeclId,
    name: &str,
    function_local: bool,
) -> bool {
    function_local
        || !anonymous_body_bound_value_names(file, declaration).contains(name)
        || capture_analysis::own_property_initializer_uses_outer_name(file, declaration, name)
}

pub(super) fn anonymous_descendant_writes_name(
    file: &File,
    declaration: DeclId,
    mut descendants: impl Iterator<Item = DeclId>,
    name: &str,
    function_local: bool,
    constructor_uses: ConstructorArgumentUses<'_>,
) -> bool {
    descendants.any(|candidate| {
        enclosing_value_visible_beside_member(file, candidate, name, function_local)
            && (anonymous_body_writes_name(file, candidate, name, constructor_uses)
                || candidate != declaration
                    && matches!(file.decl(candidate), Decl::Class(class) if class
                        .interface_delegations
                        .iter()
                        .any(|delegation| expression_writes_name(file, delegation.value, name))))
    })
}

impl Checker<'_> {
    /// Keep a capture whose binding the class-body analysis could not represent. What it costs is
    /// lowering's decision: the frontend records the semantic value even when it is read during
    /// construction, and lowering either realizes that field/constructor flow or reports its own
    /// capability failure.
    pub(super) fn keep_unsupported_local_class_capture(
        &self,
        scope: &CheckerScope<'_>,
        captures: &mut LocalClassCaptures,
    ) {
        let Some(captured) = captures.unsupported.take() else {
            return;
        };
        let Some(local) = self.lookup(scope, &captured) else {
            return;
        };
        captures.values.push(AnonymousObjectCapture {
            enum_entry_storage: local.enum_entry_storage(),
            ty: local.ty,
            shared_cell: CapturedBinding {
                delegated: local.delegate_storage_ty.is_some(),
                mutable: local.is_var,
                already_shared: local.shared_storage_cell,
                written_here: self.fn_reassigned.contains(&captured),
                source_var: self.local_properties.is_source_var(local.flow_identity),
            }
            .is_shared_cell(),
            storage_ty: local.delegate_storage_ty,
            name: captured,
            source: AnonymousObjectCaptureSource::LexicalValue,
            receiver_label: None,
            receiver: None,
            semantic_receiver: None,
            lexical_shadow_depth: 0,
            lexical_binding: local.lexical_capture_identity,
            lexical_declaration: local.lexical_declaration,
            capture_dependency: None,
            constructor_projections: Vec::new(),
            receiver_capture: None,
            receiver_role: None,
        });
    }

    /// Whether local function `f`'s capture of the binding `local` is one shared cell. The binding
    /// decides, as for a class capture: a source `var` a closure captures is always one cell, as
    /// kotlinc's `SharedVariablesLowering` makes it, and the writes `f` makes count only when they
    /// are to that exact binding. Spelling is never consulted, so a shadowing `var registry` and
    /// the context value `registry` it hides are classified apart.
    pub(super) fn local_function_capture_is_shared_cell(
        &self,
        f: &crate::ast::FunDecl,
        local: Option<&Local>,
    ) -> bool {
        let Some(local) = local else {
            return false;
        };
        let roots = match &f.body {
            FunBody::Expr(body) | FunBody::Block(body) => Some(*body),
            FunBody::None => None,
        }
        .into_iter()
        .chain(f.params.iter().filter_map(|parameter| parameter.default));
        CapturedBinding {
            delegated: local.delegate_storage_ty.is_some(),
            mutable: local.is_var,
            already_shared: local.shared_storage_cell,
            written_here: roots
                .into_iter()
                .any(|root| self.expression_writes_binding(root, local.flow_identity)),
            source_var: self.local_properties.is_source_var(local.flow_identity),
        }
        .is_shared_cell()
    }

    /// What a statement-position local class reads from its enclosing scope.
    ///
    /// Deliberately syntactic and conservative: a name the class also declares is not a capture,
    /// unless an enclosing function local already owns that spelling — the local wins inside the
    /// class, so the class must capture it (`objects/flist.kt`). A name that merely *looks* like a
    /// capture is treated as such. Over-reporting costs an unused constructor parameter (or a
    /// skipped file, when the name is one of the unmodelled kinds); under-reporting emits a class
    /// without the constructor parameter its capture needs.
    pub(super) fn local_class_captures(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: crate::ast::DeclId,
        cl: &ClassDecl,
    ) -> LocalClassCaptures {
        let anonymous_object = self.file.is_anonymous_object_class(declaration);
        let mut result = LocalClassCaptures::default();
        let mut outer: crate::fx_hash::HashSet<String> = crate::fx_hash::HashSet::default();
        scope.visit_bindings(Ns::Value, |name, _| {
            outer.insert(name.to_string());
        });
        // A local FUNCTION carries captures of its own; reaching one from a local class would have
        // to compose the two, which is not modelled.
        let mut unsupported: crate::fx_hash::HashSet<String> = crate::fx_hash::HashSet::default();
        scope.visit_bindings(Ns::Function, |name, _| {
            unsupported.insert(name.to_string());
        });
        // Reaching the enclosing INSTANCE is the second capture kind: the receiver itself, not a
        // binding in the chain. It is carried as ONE capture however many of its members are read,
        // so only the INNERMOST receiver contributes names — that is the object lowering supplies,
        // and reading a member of a further-out receiver would need a CHAIN of captures that is not
        // modelled.
        //
        // It contributes nothing unless that receiver is the DISPATCH receiver, which is what the
        // innermost label being a CLASS label says: lowering supplies the capture from `$dispatch`,
        // so with an extension receiver or a receiver lambda nearer than the enclosing class the
        // checker's `this` and the object handed to the constructor are two different values. Every
        // name then falls through to the value channel, finds no binding, and the class is rejected.
        // Assign the closure id before borrowing `this_labels`: the label reference lives for
        // the rest of this inventory, and the id table needs a mutable checker.
        let implicit_receiver_capture = scope
            .implicit_receivers_with_declarations()
            .into_iter()
            .next()
            .filter(|(_, _, identity, class_receiver)| {
                !*class_receiver && !scope.implicit_receiver_is_singleton(*identity)
            })
            .and_then(|(ty, extension, identity, class_receiver)| {
                let receiver_role = scope.implicit_receiver_role(identity);
                let receiver_capture =
                    self.implicit_receiver_capture_id(class_receiver, receiver_role);
                Some((
                    ty,
                    self.captured_receiver(
                        scope,
                        identity,
                        extension,
                        class_receiver.then_some(ty),
                    )?,
                    receiver_capture,
                    receiver_role,
                ))
            });
        let innermost_label = self.this_labels.last();
        // Class labels carry source labels, not closure identities. Keep the selected current
        // dispatch rung's declared type and normalized enclosing-class role together here;
        // a flow-narrowed `this` is a body lookup fact, not the constructor capture's ABI.
        let enclosing_receiver = innermost_label.filter(|label| label.2).and_then(|_| {
            self.declared_implicit_receivers(scope)
                .into_iter()
                .find(|receiver| receiver.current && receiver.class_receiver)
        });
        let enclosing_instance = enclosing_receiver
            .as_ref()
            .map(|receiver| receiver.declared_ty);
        let enclosing_instance_role =
            enclosing_receiver.and_then(|receiver| receiver.receiver_role);
        if implicit_receiver_capture.is_some() {
            // Receiver properties are reached through the captured receiver coordinate below; they
            // are not independent lexical values. Keeping both creates an impossible constructor
            // capture for `Receiver.() -> Unit { class Local { val x = receiverProperty } }`.
            outer.retain(|name| {
                !self.lookup(scope, name).is_some_and(|binding| {
                    matches!(
                        binding.origin,
                        ReceiverFnValueOrigin::DispatchProperty { .. }
                    )
                })
            });
        }
        let mut through_outer: crate::fx_hash::HashSet<String> = crate::fx_hash::HashSet::default();
        if let Some(internal) = enclosing_instance.and_then(Ty::obj_internal) {
            if let Some(class) = self.resolver().classifier(internal) {
                through_outer.extend(class.declared_callables.keys().cloned());
            }
            if let Some(label) = innermost_label {
                through_outer.insert(format!("this@{}", class_declaration_label(&label.0)));
            }
        }
        // A property shadows an enclosing class member of the same spelling, not an enclosing
        // function local. `fun f(head: T) { object { val head get() = head } }` captures `head`.
        for name in cl
            .props
            .iter()
            .map(|p| &p.name)
            .chain(cl.body_props.iter().map(|p| &p.name))
        {
            if self
                .lookup(scope, name)
                .is_some_and(|binding| matches!(binding.origin, ReceiverFnValueOrigin::Local))
            {
                unsupported.remove(name);
                through_outer.remove(name);
                continue;
            }
            outer.remove(name);
            unsupported.remove(name);
            through_outer.remove(name);
        }
        // A member function shadows an enclosing-instance member function, but not a lexical value
        // or local function. Those earlier scope-tower rungs still win call syntax when applicable;
        // in particular an outer receiver-function parameter named `encode` is captured by an
        // anonymous override also named `encode`.
        for name in cl.methods.iter().map(|method| &method.name) {
            through_outer.remove(name);
        }
        // Before a constructor property is stored, and for a plain parameter, the lexical local is
        // nearer than the property. A nested class there captures that value. After the store the
        // nearer binding is the property, so the nested class captures the enclosing instance.
        through_outer.retain(|name| {
            !self
                .lookup(scope, name)
                .is_some_and(|binding| binding.origin == ReceiverFnValueOrigin::Local)
        });
        // Each name belongs to exactly one channel; the nearer binding wins.
        for name in unsupported.iter().chain(&through_outer) {
            outer.remove(name);
        }
        for name in &unsupported {
            through_outer.remove(name);
        }
        // Construction-time reads must travel through the local class constructor just like member
        // reads travel through its fields. This includes an anonymous object written in a super-call:
        // its declaration body is parser-hoisted, so inspect that body's expressions explicitly and
        // make the enclosing local class carry every lexical value the anonymous constructor needs.
        let mut construction_bodies: Vec<ExprId> = Vec::new();
        // A property's delegate expression is evaluated by the constructor, like its initializer.
        for p in &cl.body_props {
            construction_bodies.extend(p.init.into_iter().chain(p.delegate));
        }
        for step in &cl.init_order {
            if let ClassInit::Block(b) = step {
                construction_bodies.push(*b);
            }
        }
        construction_bodies.extend(cl.base_args.iter().copied());
        construction_bodies.extend(
            cl.interface_delegations
                .iter()
                .map(|delegation| delegation.value),
        );
        let mut everything = outer.clone();
        everything.extend(unsupported.iter().cloned());
        everything.extend(through_outer.iter().cloned());
        let narrows = scope.local_narrowings();
        let dropped_name_reads = everything
            .iter()
            .filter(|name| {
                self.lookup(scope, name)
                    .is_some_and(|local| self.drops_name_reads(scope, name, &local))
            })
            .cloned()
            .collect::<crate::fx_hash::HashSet<_>>();
        let mut captured: Vec<String> = Vec::new();
        let mut needs_outer = false;
        let mut record_construction_uses =
            |body: ExprId,
             visible: &crate::fx_hash::HashSet<String>,
             anonymous_super_argument: bool| {
                let body = if anonymous_super_argument {
                    // The forwarded expression runs outside this constructor. A bare captured name
                    // still does not: it is read here, after the value has been passed in.
                    let Some(observed) = anonymous_super_argument_constructor_use(
                        self.file,
                        declaration,
                        body,
                        ConstructorArgumentUses::Candidates,
                    ) else {
                        return;
                    };
                    observed
                } else {
                    body
                };
                for name in used_names(self.file, body, visible, &dropped_name_reads) {
                    if unsupported.contains(&name) {
                        result.unsupported.get_or_insert(name);
                    } else if through_outer.contains(&name) {
                        // An anonymous object's super-constructor argument is evaluated at the
                        // construction site and forwarded. A property read there does not capture
                        // the enclosing instance; the same name in the object body does.
                        if !anonymous_super_argument {
                            needs_outer = true;
                        }
                    } else if !captured.contains(&name) {
                        captured.push(name);
                    }
                }
            };
        let mut primary_default_visible = everything.clone();
        for parameter in &cl.context_params {
            primary_default_visible.remove(&parameter.name);
        }
        for parameter in &cl.props {
            if let Some(default) = parameter.default {
                record_construction_uses(default, &primary_default_visible, false);
            }
            primary_default_visible.remove(&parameter.name);
        }
        for ctor in &cl.secondary_ctors {
            let mut visible = everything.clone();
            for p in &ctor.params {
                if let Some(default) = p.default {
                    record_construction_uses(default, &visible, false);
                }
                visible.remove(&p.name);
            }
            let delegation_args = match &ctor.delegation {
                CtorDelegation::None => &[][..],
                CtorDelegation::This(call) | CtorDelegation::Super(call) => call.args.as_slice(),
            };
            for body in ctor.body.into_iter().chain(delegation_args.iter().copied()) {
                record_construction_uses(body, &visible, false);
            }
        }
        let anonymous_targets = self
            .file
            .anonymous_object_classes
            .keys()
            .copied()
            .collect::<crate::fx_hash::HashSet<_>>();
        for &body in &construction_bodies {
            record_construction_uses(
                body,
                &everything,
                anonymous_object && cl.base_args.contains(&body),
            );
            let mut constructions = crate::fx_hash::HashSet::default();
            record_expression_targets(self.file, &anonymous_targets, [body], &mut constructions);
            for construction in constructions {
                let Some(&anonymous) = self.file.anonymous_object_classes.get(&construction) else {
                    continue;
                };
                let mut visible = everything.clone();
                for bound in anonymous_body_bound_value_names(self.file, anonymous) {
                    visible.remove(&bound);
                }
                for nested_body in anonymous_body_expressions(
                    self.file,
                    anonymous,
                    ConstructorArgumentUses::Candidates,
                ) {
                    record_construction_uses(nested_body, &visible, false);
                }
            }
        }
        // A classifier nested in a local class is parser-hoisted, but it is still lexically inside
        // that local class. Any enclosing local used by the nested declaration must first be
        // carried by the outer local classifier; an `inner class Inner : Base({ value })` reaches
        // `value` through its captured outer instance. Scan the parser's explicit ownership edge,
        // never internal-name prefixes, so sibling local classes cannot leak captures into one
        // another.
        let local_statement =
            self.file
                .local_class_decls
                .iter()
                .find_map(
                    |(statement, declaration)| match self.file.decl(*declaration) {
                        Decl::Class(candidate) if candidate.span == cl.span => Some(*statement),
                        Decl::Class(_) | Decl::Fun(_) | Decl::Property(_) => None,
                    },
                );
        if let Some(nested) =
            local_statement.and_then(|statement| self.file.local_class_nested.get(&statement))
        {
            for declaration in nested {
                let Decl::Class(nested) = self.file.decl(*declaration) else {
                    continue;
                };
                let bodies =
                    nested
                        .base_args
                        .iter()
                        .copied()
                        .chain(
                            nested
                                .interface_delegations
                                .iter()
                                .map(|delegation| delegation.value),
                        )
                        .chain(nested.props.iter().filter_map(|property| property.default))
                        .chain(
                            nested
                                .methods
                                .iter()
                                .filter_map(|method| match method.body {
                                    FunBody::Expr(body) | FunBody::Block(body) => Some(body),
                                    FunBody::None => None,
                                }),
                        )
                        .chain(
                            nested
                                .body_props
                                .iter()
                                .filter_map(|property| property.init),
                        )
                        .chain(nested.body_props.iter().filter_map(
                            |property| match property.getter {
                                Some(FunBody::Expr(body) | FunBody::Block(body)) => Some(body),
                                Some(FunBody::None) | None => None,
                            },
                        ))
                        .chain(nested.init_order.iter().filter_map(|step| match step {
                            ClassInit::Block(body) => Some(*body),
                            ClassInit::PropInit(_) => None,
                        }));
                for body in bodies {
                    record_construction_uses(body, &everything, false);
                }
            }
        }
        // A mutable enclosing local written from any parser-hoisted class body is shared storage,
        // even when the outer function's direct AST walk cannot reach that member expression.
        let mut class_reassigned = crate::fx_hash::HashSet::default();
        for body in local_class_capture_expressions(cl) {
            collect_all_reassigned(self.file, body, &mut class_reassigned);
        }
        // Member defaults and bodies may capture. A parameter enters scope only after its own
        // default is checked, then remains hidden for later defaults and the body.
        for m in &cl.methods {
            let mut visible = everything.clone();
            for parameter in &m.params {
                if let Some(default) = parameter.default {
                    record_construction_uses(default, &visible, false);
                }
                visible.remove(&parameter.name);
            }
            if let FunBody::Expr(e) | FunBody::Block(e) = m.body {
                record_construction_uses(e, &visible, false);
            }
        }
        for p in &cl.body_props {
            if let Some(FunBody::Expr(e) | FunBody::Block(e)) = p.getter {
                record_construction_uses(e, &everything, false);
            }
        }
        if anonymous_object {
            for argument in &cl.base_args {
                match self.anonymous_super_argument_disposition(declaration, *argument) {
                    AnonymousSuperDisposition::Forward => {
                        result.forwarded_super_arguments.push(*argument);
                    }
                    AnonymousSuperDisposition::StayImplicitReceiver(_) => needs_outer = true,
                    AnonymousSuperDisposition::StayLexical
                    | AnonymousSuperDisposition::StayClosure
                    | AnonymousSuperDisposition::StayConstant
                    | AnonymousSuperDisposition::Unresolved => {}
                }
            }
        }
        // The enclosing instance goes FIRST: lowering identifies it by POSITION (field 0), which is
        // what both an outer member read and a `this@Outer` go through. A named singleton enclosing
        // class is materialized directly as a singleton, so nested local classes never capture `this$0`.
        if needs_outer
            && !enclosing_receiver
                .as_ref()
                .is_some_and(|receiver| self.is_singleton_class_receiver(receiver))
        {
            match (enclosing_instance, enclosing_instance_role) {
                (Some(outer), Some(role)) => result.values.push(AnonymousObjectCapture {
                    enum_entry_storage: None,
                    name: "this$0".to_string(),
                    ty: outer,
                    shared_cell: false,
                    storage_ty: None,
                    source: AnonymousObjectCaptureSource::EnclosingInstance {
                        current: true,
                        depth: 0,
                    },
                    receiver_label: None,
                    receiver: Some(super::anonymous_object_capture::enclosing_instance(outer)),
                    semantic_receiver: Some(AnonymousObjectReceiverSource::EnclosingInstance {
                        current: true,
                        depth: 0,
                    }),
                    lexical_shadow_depth: 0,
                    lexical_binding: None,
                    lexical_declaration: None,
                    capture_dependency: None,
                    constructor_projections: Vec::new(),
                    receiver_capture: None,
                    receiver_role: Some(role),
                }),
                _ => {
                    result.unsupported.get_or_insert("this".to_string());
                }
            }
        }
        // A local classifier is emitted as a separate body unit, so an enclosing receiver-lambda
        // or extension receiver must cross the same constructor/field boundary as a lexical value.
        // The nearest receiver is recorded before the body is checked, at the coordinate selected
        // here. The local-class statement drops it afterwards when the body never reads it, so an
        // unused extension receiver does not become a constructor parameter.
        if let Some((receiver, receiver_name, receiver_capture, receiver_role)) =
            implicit_receiver_capture
        {
            result.values.push(AnonymousObjectCapture {
                enum_entry_storage: None,
                name: "this$receiver".to_string(),
                ty: receiver,
                shared_cell: false,
                storage_ty: None,
                source: AnonymousObjectCaptureSource::ImplicitReceiver {
                    current: true,
                    depth: 0,
                },
                receiver_label: innermost_label
                    .filter(|(_, _, is_class, _)| !*is_class)
                    .map(|(label, _, _, _)| label.clone().into_boxed_str()),
                receiver: Some(receiver_name),
                semantic_receiver: Some(AnonymousObjectReceiverSource::ImplicitReceiver {
                    current: true,
                    depth: 0,
                }),
                lexical_shadow_depth: 0,
                lexical_binding: None,
                lexical_declaration: None,
                capture_dependency: None,
                constructor_projections: Vec::new(),
                receiver_capture,
                receiver_role,
            });
        }
        // Field order only; the published constructor layout follows kotlinc's first use, which is
        // known once the class body has been checked.
        captured.sort();
        for name in captured {
            let Some(local) = self.lookup(scope, &name) else {
                result.unsupported.get_or_insert(name);
                continue;
            };
            let source = match local.origin {
                ReceiverFnValueOrigin::ClassStorage(storage) => {
                    AnonymousObjectCaptureSource::ClassStorage(storage)
                }
                ReceiverFnValueOrigin::EnumEntryPropertyStorage { owner, field, .. } => {
                    AnonymousObjectCaptureSource::EnumEntryPropertyStorage { owner, field }
                }
                _ => AnonymousObjectCaptureSource::LexicalValue,
            };
            result.values.push(AnonymousObjectCapture {
                enum_entry_storage: local.enum_entry_storage(),
                // Smart-cast state is a fact about this control-flow point, not the type of a
                // mutable cell captured by a separately checked classifier body.
                ty: if local.is_var {
                    local.ty
                } else {
                    narrows.get(&name).copied().unwrap_or(local.ty)
                },
                shared_cell: CapturedBinding {
                    delegated: local.delegate_storage_ty.is_some(),
                    mutable: local.is_var,
                    already_shared: local.shared_storage_cell,
                    written_here: self.fn_reassigned.contains(&name)
                        || class_reassigned.contains(&name),
                    source_var: self.local_properties.is_source_var(local.flow_identity),
                }
                .is_shared_cell(),
                storage_ty: local.delegate_storage_ty,
                name,
                source,
                receiver_label: None,
                receiver: None,
                semantic_receiver: None,
                lexical_shadow_depth: 0,
                lexical_binding: local.lexical_capture_identity,
                lexical_declaration: local.lexical_declaration,
                capture_dependency: None,
                constructor_projections: Vec::new(),
                receiver_capture: None,
                receiver_role: None,
            });
        }
        result
    }

    /// Whether an anonymous super-constructor argument stays in that constructor.
    ///
    /// A cast or `!!` peels to the value that was checked. That value stays when resolution recorded
    /// an exact capturable lexical binding for this expression, or when checking has already
    /// accepted it as a compile-time constant. A missing type or `Ty::Error` is not a forward: the
    /// frontend error stands, and the argument is not rewritten into a constructor parameter.
    fn anonymous_super_argument_disposition(
        &self,
        declaration: DeclId,
        argument: ExprId,
    ) -> AnonymousSuperDisposition {
        let core = peel_super_type_operators(self.file, argument);
        let Some(ty) = self.expr_types.get(core.0 as usize).copied() else {
            return AnonymousSuperDisposition::Unresolved;
        };
        if ty == Ty::Error || ty.mentions_error() {
            return AnonymousSuperDisposition::Unresolved;
        }
        // An anonymous-super argument is evaluated at its construction site, including closure
        // creation. The current forward record transports a whole selected parameter; vararg
        // contributions retain their existing constructor path until their array is packed there.
        if (ConstructorArgumentUses::Checked {
            expressions: &self.expr_lowers,
            types: &self.expr_types,
            delegations: &self.resolved_primary_ctor_delegations,
        })
        .retains_closure(self.file, declaration, core)
        {
            return AnonymousSuperDisposition::StayClosure;
        }
        if super::constant_evaluation::is_checked_ir_constant(
            self.checked_constant_context(),
            core,
            ty,
        ) {
            return AnonymousSuperDisposition::StayConstant;
        }
        match self.anonymous_super_read_provenance.get(&core) {
            Some(AnonymousSuperReadProvenance::LexicalBinding(_)) => {
                AnonymousSuperDisposition::StayLexical
            }
            Some(AnonymousSuperReadProvenance::ImplicitReceiver {
                identity,
                current,
                receiver_depth,
            }) if self
                .resolved_primary_ctor_delegations
                .get(&declaration)
                .and_then(|delegation| delegation.outer_receiver.as_ref())
                .is_some_and(|outer| {
                    outer.current == *current && outer.receiver_depth == *receiver_depth
                }) =>
            {
                AnonymousSuperDisposition::StayImplicitReceiver(*identity)
            }
            Some(AnonymousSuperReadProvenance::ImplicitReceiver { .. }) => {
                AnonymousSuperDisposition::Forward
            }
            None => AnonymousSuperDisposition::Forward,
        }
    }

    /// A missing or error type on a typed anonymous super argument is a frontend error. An error
    /// already reported for this file, including a silent one pinned to the expression, stands.
    fn report_unresolved_anonymous_super_argument(&mut self, argument: ExprId) {
        let core = peel_super_type_operators(self.file, argument);
        let span = self.span(argument);
        let has_argument_error = self.diags.diags.iter().any(|diagnostic| {
            diagnostic.severity == crate::diag::Severity::Error
                && diagnostic.file == self.file_index
                && diagnostic.span.lo >= span.lo
                && diagnostic.span.hi <= span.hi
        });
        if self.silent_error_exprs.contains(&core) || has_argument_error {
            return;
        }
        self.diags
            .internal_error(span, "anonymous super argument has no resolved type");
    }

    /// Publish super-constructor arguments of an expression-position anonymous object after its
    /// arguments have been typed. Statement-position objects publish from the local-class capture
    /// walk; both use the same stay rule while the lexical bindings are still in scope.
    pub(super) fn publish_anonymous_super_forwards(
        &mut self,
        declaration: DeclId,
        arguments: &[ExprId],
    ) {
        let mut forwarded = Vec::new();
        for argument in arguments {
            match self.anonymous_super_argument_disposition(declaration, *argument) {
                AnonymousSuperDisposition::Forward => forwarded.push(*argument),
                AnonymousSuperDisposition::StayImplicitReceiver(identity) => {
                    // Only a bare selected property stays in the anonymous constructor. Its exact
                    // receiver is therefore a constructor capture use; complex expressions remain
                    // construction-site forwards and never reach this accounting path.
                    self.implicit_receiver_identity_uses.record(
                        identity,
                        receiver_uses::ReceiverUseSite::Expression(*argument),
                    );
                }
                AnonymousSuperDisposition::StayLexical
                | AnonymousSuperDisposition::StayClosure
                | AnonymousSuperDisposition::StayConstant => {}
                AnonymousSuperDisposition::Unresolved => {
                    self.report_unresolved_anonymous_super_argument(*argument);
                }
            }
        }
        if forwarded.is_empty() {
            self.discovered_anonymous_super_forwards
                .remove(&declaration);
        } else {
            self.discovered_anonymous_super_forwards
                .insert(declaration, forwarded);
        }
    }

    /// Names a lifted local function may capture as values.
    ///
    /// The nearest binding of a spelling wins. A dispatch property, class-storage capture, or enum
    /// entry is reached through its receiver, so an outer local of that spelling is not a second
    /// capture. After a constructor property is stored, that property hides the parameter.
    pub(super) fn capturable_local_names(
        scope: &CheckerScope<'_>,
        own_parameters: &crate::fx_hash::HashSet<String>,
    ) -> crate::fx_hash::HashSet<String> {
        let mut seen = crate::fx_hash::HashSet::default();
        let mut names = crate::fx_hash::HashSet::default();
        scope.visit_bindings(Ns::Value, |name, binding| {
            if !seen.insert(name.to_string()) {
                return;
            }
            let member = binding.value().is_some_and(|local| {
                matches!(
                    local.origin,
                    ReceiverFnValueOrigin::DispatchProperty { .. }
                        | ReceiverFnValueOrigin::ClassStorage(_)
                        | ReceiverFnValueOrigin::EnumEntryPropertyStorage { .. }
                )
            });
            if member || own_parameters.contains(name) {
                return;
            }
            names.insert(name.to_string());
        });
        names
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AnonymousSuperDisposition {
    StayLexical,
    StayImplicitReceiver((usize, usize)),
    StayClosure,
    StayConstant,
    Forward,
    Unresolved,
}

/// Binding-time provenance of a bare value read considered for anonymous-super forwarding.
///
/// The payload is an exact scope identity, never source spelling. A receiver property remains in
/// the anonymous constructor and makes that receiver an explicit capture use; a lexical binding
/// remains because its value already crosses the constructor boundary through capture storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AnonymousSuperReadProvenance {
    LexicalBinding(u32),
    ImplicitReceiver {
        identity: (usize, usize),
        current: bool,
        receiver_depth: usize,
    },
}

/// The expression a cast operator wraps. kotlinc lowers `as` / `as?` as `IrTypeOperatorCall`,
/// which stays in the anonymous constructor around a constant or read core value; `!!` is an
/// `IrCall` (`CHECK_NOT_NULL`) evaluated at the construction site and forwarded.
fn peel_super_type_operators(file: &File, mut expression: ExprId) -> ExprId {
    while let Expr::As { operand, .. } = file.expr(expression) {
        expression = *operand;
    }
    expression
}

#[cfg(test)]
mod tests {
    fn forwarded_super_argument_count(source: &str) -> usize {
        let mut diagnostics = crate::diag::DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let errors = diagnostics
            .diags
            .iter()
            .filter(|diag| diag.severity == crate::diag::Severity::Error)
            .collect::<Vec<_>>();
        assert!(errors.is_empty(), "{source}: {errors:?}");
        let info = info.expect("resolved type info");
        let declaration = *file
            .anonymous_object_classes
            .values()
            .next()
            .expect("anonymous object declaration");
        info.anonymous_forwarded_super_arguments
            .get(&declaration)
            .map_or(0, Vec::len)
    }

    #[test]
    fn constant_null_super_arguments_stay_in_anonymous_constructor() {
        for source in [
            "open class Base(val p: Any?)\nfun make() = object : Base(null) {}",
            "open class Base(val p: Any?)\nfun make() = object : Base((null)) {}",
            "open class Base(val p: Any?)\nfun make() = object : Base(null as Base?) {}",
            "open class Base(val p: Any?)\nfun make() = object : Base(null as? Base) {}",
        ] {
            assert_eq!(
                forwarded_super_argument_count(source),
                0,
                "expected constant null to stay in constructor for {source}"
            );
        }
    }

    #[test]
    fn not_null_assertion_and_branching_super_arguments_are_forwarded() {
        for source in [
            "open class Base(val p: Any?)\nfun make() = object : Base(null!!) {}",
            "open class Base(val p: Any?)\nfun make() = object : Base(1!!) {}",
            "open class Base(val p: Any?)\nfun make(x: Any?) = object : Base(x!!) {}",
            "open class Base(val p: Any?)\nfun make(flag: Boolean) = object : Base(if (flag) null else null) {}",
        ] {
            assert_eq!(
                forwarded_super_argument_count(source),
                1,
                "expected super argument to be forwarded for {source}"
            );
        }
    }
}
