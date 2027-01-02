//! Backend-neutral lifting provenance for the callables a file declares in executable code.
//!
//! kotlinc lifts every lambda and local function out of the body it was written in
//! (`LocalDeclarationsLowering`) and names the result after the declarations around it:
//! `outer$inner`, `outer$lambda$0`, `outer$inner$lambda$2`. The numbers come from ONE sequence per
//! lexical owner and outermost declaration name, which the lambdas and the local functions whose
//! name is already taken there share, in source order. Overloads share it, as do a class's
//! constructors and initializers (all `<init>`).
//!
//! This walk records where each lambda and local function sits in that sequence. Whether a lambda
//! takes a number depends on its type (a suspend lambda becomes a class of its own and is not
//! lifted), so the numbers themselves are assigned once checking has decided that.
//!
//! What the walk visits mirrors kotlinc's tree at that phase:
//! - A property's initializer is named after the property, its delegate after `<name>$delegate`
//!   and its accessors `<get-name>`/`<set-name>`.
//! - Constructor parameter defaults, superclass arguments, enum entry arguments, `init` blocks and
//!   secondary constructors are all `<init>`. An enum entry with a body is a class of its own for
//!   its members.
//! - A local delegated property's accessors are local functions without a source name: each takes
//!   a position after the delegate expression, like a lambda.
//! - A local class or an anonymous object starts sequences of its own.

use crate::fx_hash::{HashMap, HashSet};

use crate::ast::{
    ClassDecl, ClassInit, CtorDelegation, Decl, DeclId, Expr, ExprId, File, FunBody, FunDecl,
    LiftingSite, LiftingStep, LocalDelegateProvenance, PropDecl, Stmt, StmtId,
};
use crate::lifting_provenance::LiftingCallableKind;

/// The counters of one file, carried across its declaration units.
#[derive(Default)]
pub(super) struct LiftingCounters {
    /// The next source position of each sequence.
    sequences: HashMap<(String, String), u32>,
    /// The next ordinal of each lexical owner's local delegated properties.
    delegated_locals: HashMap<String, u32>,
}

/// The sites one walk records for a file's lambdas and local functions.
#[derive(Default)]
pub(super) struct LiftingSites {
    /// Keyed by the lambda or `::` reference expression.
    pub expressions: HashMap<u32, LiftingSite>,
    pub local_functions: HashMap<StmtId, LiftingSite>,
    pub local_delegates: HashMap<StmtId, LocalDelegateProvenance>,
}

/// One sequence and the local callables enclosing the walk's current position in it.
#[derive(Clone)]
struct Scope {
    owner: String,
    owner_is_local: bool,
    container: String,
    path: Vec<LiftingStep>,
    in_parameter_default: bool,
}

impl Scope {
    fn new(owner: Owner<'_>, container: impl Into<String>) -> Self {
        Self {
            owner: owner.label.to_string(),
            owner_is_local: owner.is_local,
            container: container.into(),
            path: Vec::new(),
            in_parameter_default: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Owner<'a> {
    label: &'a str,
    is_local: bool,
}

enum Child {
    Expr(ExprId),
    Stmt(StmtId),
}

struct Walker<'a> {
    file: &'a File,
    counters: &'a mut LiftingCounters,
    sites: LiftingSites,
    visited_exprs: HashSet<ExprId>,
    visited_nested_classifiers: HashSet<DeclId>,
    /// Each local delegated property walked, with its lexical owner.
    local_delegate_owners: Vec<(StmtId, String)>,
}

/// Record the lifting site of every lambda, `::` reference and local function `file` declares.
pub(super) fn record(file: &File, counters: &mut LiftingCounters) -> LiftingSites {
    let mut walker = Walker {
        file,
        counters,
        sites: LiftingSites::default(),
        visited_exprs: HashSet::default(),
        visited_nested_classifiers: HashSet::default(),
        local_delegate_owners: Vec::new(),
    };
    let anonymous = file
        .anonymous_object_classes
        .values()
        .copied()
        .collect::<crate::fx_hash::HashSet<_>>();
    for &declaration in &file.decls {
        if anonymous.contains(&declaration) || file.is_local_declaration(declaration) {
            continue;
        }
        match file.decl(declaration) {
            Decl::Fun(function) => walker.function(
                function,
                Owner {
                    label: "file",
                    is_local: false,
                },
            ),
            Decl::Property(property) => walker.property(
                property,
                Owner {
                    label: "file",
                    is_local: false,
                },
            ),
            Decl::Class(class) => {
                let label = format!("class:{}", class.name);
                walker.class_body(
                    class,
                    Owner {
                        label: &label,
                        is_local: false,
                    },
                    false,
                );
            }
        }
    }
    walker.number_local_delegates();
    walker.sites
}

impl Walker<'_> {
    /// Number the local delegated properties of each lexical owner in source order, which kotlinc
    /// spells `<v#N>`. The walk itself visits a class's initializers before its functions, and the
    /// file's declaration units arrive in source order.
    fn number_local_delegates(&mut self) {
        let spans = &self.file.stmt_spans;
        let mut walked = std::mem::take(&mut self.local_delegate_owners);
        walked.sort_by_key(|(statement, _)| spans.get(statement.0 as usize).map(|span| span.lo));
        for (statement, owner) in walked {
            let next = self.counters.delegated_locals.entry(owner).or_insert(0);
            if let Some(provenance) = self.sites.local_delegates.get_mut(&statement) {
                provenance.ordinal = *next;
            }
            *next += 1;
        }
    }

    /// `scope` extended by the next position of its sequence, for the callable written at source
    /// offset `written`.
    fn next(
        &mut self,
        scope: &Scope,
        kind: LiftingCallableKind,
        name: Option<&str>,
        written: u32,
    ) -> Scope {
        // A local class numbers across its sequences in source order, so its positions are source
        // offsets, which compare between sequences.
        let position = if scope.owner_is_local {
            written
        } else {
            let counter = self
                .counters
                .sequences
                .entry((scope.owner.clone(), scope.container.clone()))
                .or_insert(0);
            let position = *counter;
            *counter += 1;
            position
        };
        let mut path = scope.path.clone();
        path.push(LiftingStep {
            kind,
            name: name.map(str::to_string),
            position,
        });
        Scope {
            owner: scope.owner.clone(),
            owner_is_local: scope.owner_is_local,
            container: scope.container.clone(),
            path,
            in_parameter_default: scope.in_parameter_default,
        }
    }

    fn site(scope: &Scope) -> LiftingSite {
        LiftingSite {
            owner: scope.owner.clone(),
            owner_is_local: scope.owner_is_local,
            container: scope.container.clone(),
            path: scope.path.clone(),
            in_parameter_default: scope.in_parameter_default,
        }
    }

    fn function(&mut self, function: &FunDecl, owner: Owner<'_>) {
        let scope = Scope::new(owner, function.name.as_str());
        self.function_body(function, &scope);
    }

    fn function_body(&mut self, function: &FunDecl, scope: &Scope) {
        let default_scope = Scope {
            in_parameter_default: true,
            ..scope.clone()
        };
        for default in function
            .params
            .iter()
            .filter_map(|parameter| parameter.default)
        {
            self.expr(default, &default_scope);
        }
        self.body(&function.body, scope);
    }

    fn body(&mut self, body: &FunBody, scope: &Scope) {
        match body {
            FunBody::Expr(root) | FunBody::Block(root) => self.expr(*root, scope),
            FunBody::None => {}
        }
    }

    fn property(&mut self, property: &PropDecl, owner: Owner<'_>) {
        if let Some(initializer) = property.init {
            self.expr(initializer, &Scope::new(owner, property.name.as_str()));
        }
        if let Some(delegate) = property.delegate {
            self.expr(
                delegate,
                &Scope::new(owner, format!("{}$delegate", property.name)),
            );
        }
        if let Some(getter) = &property.getter {
            self.body(
                getter,
                &Scope::new(owner, format!("<get-{}>", property.name)),
            );
        }
        if let Some(body) = property
            .setter
            .as_ref()
            .and_then(|setter| setter.body.as_ref())
        {
            self.body(body, &Scope::new(owner, format!("<set-{}>", property.name)));
        }
    }

    /// Walk a classifier's members under `owner`. `anonymous` is set for an anonymous object, whose
    /// super-constructor arguments its construction site has already walked.
    fn class_body(&mut self, class: &ClassDecl, owner: Owner<'_>, anonymous: bool) {
        let initializer = Scope::new(owner, "<init>");
        for default in class.props.iter().filter_map(|parameter| parameter.default) {
            self.expr(default, &initializer);
        }
        if !anonymous {
            for argument in &class.base_args {
                self.expr(*argument, &initializer);
            }
        }
        for (index, delegation) in class.interface_delegations.iter().enumerate() {
            self.expr(
                delegation.value,
                &Scope::new(owner, format!("$$delegate_{index}")),
            );
        }
        for entry in &class.enum_entries {
            let has_body = !self.file.enum_entry_methods(entry).is_empty()
                || !self.file.enum_entry_properties(entry).is_empty()
                || !self.file.enum_entry_init_order(entry).is_empty();
            // An entry with a body is its own class, whose constructor evaluates the entry's
            // arguments, so kotlinc numbers them there, ahead of the entry's initializers.
            if has_body {
                let entry_label = format!("{}.{}", owner.label, entry.name);
                let entry_owner = Owner {
                    label: &entry_label,
                    is_local: owner.is_local,
                };
                let entry_initializer = Scope::new(entry_owner, "<init>");
                for argument in &entry.args {
                    self.expr(*argument, &entry_initializer);
                }
                self.initializers(
                    self.file.enum_entry_init_order(entry),
                    self.file.enum_entry_properties(entry),
                    entry_owner,
                );
                for method in self.file.enum_entry_methods(entry) {
                    self.function(method, entry_owner);
                }
            } else {
                for argument in &entry.args {
                    self.expr(*argument, &initializer);
                }
            }
        }
        // `init` blocks and secondary constructors share `<init>`, in source order.
        let mut constructors = class.secondary_ctors.iter().collect::<Vec<_>>();
        constructors.sort_by_key(|constructor| constructor.span.lo);
        let mut constructors = constructors.into_iter().peekable();
        for step in &class.init_order {
            match step {
                ClassInit::Block(block) => {
                    let start = self.file.expr_spans[block.0 as usize].lo;
                    while let Some(constructor) =
                        constructors.next_if(|constructor| constructor.span.lo < start)
                    {
                        self.secondary_constructor(constructor, &initializer);
                    }
                    self.expr(*block, &initializer);
                }
                ClassInit::PropInit(index) => self.property(&class.body_props[*index], owner),
            }
        }
        for constructor in constructors {
            self.secondary_constructor(constructor, &initializer);
        }
        self.uninitialized_properties(&class.init_order, &class.body_props, owner);
        for method in &class.methods {
            self.function(method, owner);
        }
    }

    fn initializers(&mut self, order: &[ClassInit], properties: &[PropDecl], owner: Owner<'_>) {
        let initializer = Scope::new(owner, "<init>");
        for step in order {
            match step {
                ClassInit::Block(block) => self.expr(*block, &initializer),
                ClassInit::PropInit(index) => self.property(&properties[*index], owner),
            }
        }
        self.uninitialized_properties(order, properties, owner);
    }

    /// An interface or computed member property initializes nothing in `order`, yet its getter and
    /// setter bodies still declare local callables that need lifting sites.
    fn uninitialized_properties(
        &mut self,
        order: &[ClassInit],
        properties: &[PropDecl],
        owner: Owner<'_>,
    ) {
        for (index, property) in properties.iter().enumerate() {
            let initialized = order.iter().any(
                |step| matches!(step, ClassInit::PropInit(initialized) if *initialized == index),
            );
            if !initialized {
                self.property(property, owner);
            }
        }
    }

    fn secondary_constructor(&mut self, constructor: &crate::ast::SecondaryCtor, scope: &Scope) {
        for default in constructor
            .params
            .iter()
            .filter_map(|parameter| parameter.default)
        {
            self.expr(default, scope);
        }
        match &constructor.delegation {
            CtorDelegation::This(call) | CtorDelegation::Super(call) => {
                for argument in &call.args {
                    self.expr(*argument, scope);
                }
            }
            CtorDelegation::None => {}
        }
        if let Some(body) = constructor.body {
            self.expr(body, scope);
        }
    }

    fn expr(&mut self, expression: ExprId, scope: &Scope) {
        if !self.visited_exprs.insert(expression) {
            return;
        }
        let file = self.file;
        match file.expr(expression) {
            Expr::Lambda { body, .. } => {
                let written = file.expr_spans[expression.0 as usize].lo;
                let own = self.next(scope, LiftingCallableKind::Lambda, None, written);
                self.sites
                    .expressions
                    .insert(expression.0, Self::site(&own));
                self.expr(*body, &own);
            }
            Expr::CallableRef { receiver, .. } => {
                if let Some(receiver) = *receiver {
                    self.expr(receiver, scope);
                }
                let written = file.expr_spans[expression.0 as usize].lo;
                let own = self.next(scope, LiftingCallableKind::CallableReference, None, written);
                self.sites
                    .expressions
                    .insert(expression.0, Self::site(&own));
            }
            Expr::Call { .. } if file.anonymous_object_classes.contains_key(&expression) => {
                let declaration = file.anonymous_object_classes[&expression];
                let Decl::Class(class) = file.decl(declaration) else {
                    return;
                };
                for argument in &class.base_args {
                    self.expr(*argument, scope);
                }
                let owner = Self::local_owner("anonymous", file.expr_spans[expression.0 as usize]);
                self.class_body(
                    class,
                    Owner {
                        label: &owner,
                        is_local: true,
                    },
                    true,
                );
            }
            _ => {
                let children = std::cell::RefCell::new(Vec::new());
                file.any_child_expr(
                    expression,
                    &mut |child| {
                        children.borrow_mut().push(Child::Expr(child));
                        false
                    },
                    &mut |statement| {
                        children.borrow_mut().push(Child::Stmt(statement));
                        false
                    },
                );
                for child in children.into_inner() {
                    match child {
                        Child::Expr(child) => self.expr(child, scope),
                        Child::Stmt(statement) => self.stmt(statement, scope),
                    }
                }
            }
        }
    }

    /// The sequence owner of a local class or anonymous object, keyed by where the file writes it.
    /// A declaration id is only unique within its declaration unit, while the sequences span the
    /// whole file: two units' anonymous objects would otherwise share one owner and number on.
    fn local_owner(kind: &str, written: crate::diag::Span) -> String {
        format!("{kind}@{}", written.lo)
    }

    /// Walk the classifiers nested in the local class `statement` declares. They are hoisted out
    /// of its body, and the file walk skips every declaration of a local class, so nothing else
    /// reaches their members. A hoisted anonymous object is walked where it is constructed.
    fn local_class_members(&mut self, statement: StmtId) {
        let file = self.file;
        let Some(nested) = file.local_class_nested.get(&statement) else {
            return;
        };
        for &declaration in nested {
            // A local class declared inside a member lists its own nested classifiers too, so
            // the outer class's list repeats them.
            if file
                .anonymous_object_classes
                .values()
                .any(|&object| object == declaration)
                || !self.visited_nested_classifiers.insert(declaration)
            {
                continue;
            }
            if let Decl::Class(class) = file.decl(declaration) {
                let owner = Self::local_owner("local", class.name_span);
                self.class_body(
                    class,
                    Owner {
                        label: &owner,
                        is_local: true,
                    },
                    false,
                );
            }
        }
    }

    fn stmt(&mut self, statement: StmtId, scope: &Scope) {
        let file = self.file;
        match file.stmt(statement) {
            Stmt::LocalFun(function) => {
                let own = self.next(
                    scope,
                    LiftingCallableKind::LocalFunction,
                    Some(&function.name),
                    file.stmt_spans[statement.0 as usize].lo,
                );
                self.sites
                    .local_functions
                    .insert(statement, Self::site(&own));
                self.function_body(function, &own);
            }
            Stmt::LocalDelegate {
                is_var, delegate, ..
            } => {
                self.expr(*delegate, scope);
                // Its accessors are local functions without a source name.
                let accessors = if *is_var { 2 } else { 1 };
                let accessors = (0..accessors)
                    .map(|accessor| {
                        Self::site(&self.next(
                            scope,
                            LiftingCallableKind::LocalDelegatedPropertyAccessor,
                            None,
                            // The accessors follow their delegate expression, the getter first.
                            file.expr_spans[delegate.0 as usize].hi + accessor,
                        ))
                    })
                    .collect();
                // Numbered once the whole unit is walked: see `number_local_delegates`.
                let provenance = LocalDelegateProvenance {
                    accessors,
                    ordinal: 0,
                };
                self.sites.local_delegates.insert(statement, provenance);
                self.local_delegate_owners
                    .push((statement, scope.owner.clone()));
            }
            Stmt::LocalClass(_) => {
                if let Some(&declaration) = file.local_class_decls.get(&statement) {
                    if let Decl::Class(hoisted) = file.decl(declaration) {
                        let owner =
                            Self::local_owner("local", file.stmt_spans[statement.0 as usize]);
                        self.class_body(
                            hoisted,
                            Owner {
                                label: &owner,
                                is_local: true,
                            },
                            false,
                        );
                    }
                }
                self.local_class_members(statement);
            }
            _ => {
                let mut children = Vec::new();
                file.any_child_stmt(statement, &mut |child| {
                    children.push(child);
                    false
                });
                for child in children {
                    self.expr(child, scope);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_lifting_sites_in_interface_property_accessors() {
        let source = r#"
interface Api {
    val action: suspend () -> String
        get() = { "OK" }
    var sink: String
        get() = ""
        set(value) {
            fun format() = value
            val build = { format() }
            build()
        }
}
"#;
        let mut diags = crate::diag::DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diags);
        let file = crate::parser::parse(source, &tokens, &mut diags);
        assert!(diags.diags.is_empty(), "{:?}", diags.diags);

        let sites = record(&file, &mut LiftingCounters::default());
        let getter_lambda = sites
            .expressions
            .values()
            .find(|site| site.owner == "class:Api" && site.container == "<get-action>")
            .expect("interface property getter lambda must receive a lifting site");
        assert_eq!(getter_lambda.path.len(), 1);

        let setter_local = sites
            .local_functions
            .values()
            .find(|site| site.owner == "class:Api" && site.container == "<set-sink>")
            .expect("interface property setter local function must receive a lifting site");
        assert_eq!(setter_local.path[0].name.as_deref(), Some("format"));

        let setter_lambda = sites
            .expressions
            .values()
            .find(|site| site.owner == "class:Api" && site.container == "<set-sink>")
            .expect("interface property setter lambda must receive a lifting site");
        assert_eq!(setter_lambda.path.len(), 1);
    }

    #[test]
    fn shared_when_subject_and_compound_index_lambdas_lift_once() {
        let source = r#"
inline fun pick(block: () -> Int): Int = block()
fun matchSubject(xs: List<Int>): Int {
    return when (pick { 1 }) {
        in xs -> 10
        is Int -> pick { 2 }
        else -> 3
    }
}
fun compoundIndex(arr: IntArray) {
    arr[pick { 0 }] += pick { 1 }
}
"#;
        let mut diags = crate::diag::DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diags);
        let file = crate::parser::parse(source, &tokens, &mut diags);
        assert!(diags.diags.is_empty(), "{:?}", diags.diags);

        let sites = record(&file, &mut LiftingCounters::default());
        let mut match_lambdas: Vec<_> = sites
            .expressions
            .iter()
            .filter(|(_, site)| site.container == "matchSubject")
            .map(|(expr, site)| (file.expr_spans[*expr as usize].lo, site.path[0].position))
            .collect();
        match_lambdas.sort_unstable();
        assert_eq!(match_lambdas.len(), 2);
        assert_eq!(match_lambdas[0].1, 0);
        assert_eq!(match_lambdas[1].1, 1);

        let mut compound_lambdas: Vec<_> = sites
            .expressions
            .iter()
            .filter(|(_, site)| site.container == "compoundIndex")
            .map(|(expr, site)| (file.expr_spans[*expr as usize].lo, site.path[0].position))
            .collect();
        compound_lambdas.sort_unstable();
        assert_eq!(compound_lambdas.len(), 2);
        assert_eq!(compound_lambdas[0].1, 0);
        assert_eq!(compound_lambdas[1].1, 1);
    }

    #[test]
    fn backticked_top_level_class_is_not_treated_as_local_owner() {
        let source = r#"
inline fun <T> r(noinline f: () -> T): T = f()
class `a@b`(val p: Int) {
    fun a() = r { p }
    fun b() = r { p + 1 }
    val c = r { p }
}
fun outer(p: Int) {
    class Local {
        fun a() = r { p }
        fun b() = r { p + 1 }
    }
    val obj = object {
        fun a() = r { p }
    }
}
"#;
        let mut diags = crate::diag::DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diags);
        let file = crate::parser::parse(source, &tokens, &mut diags);
        assert!(diags.diags.is_empty(), "{:?}", diags.diags);

        let sites = record(&file, &mut LiftingCounters::default());
        for container in ["a", "b", "c"] {
            let site = sites
                .expressions
                .values()
                .find(|site| site.owner == "class:a@b" && site.container == container)
                .unwrap_or_else(|| panic!("missing lambda site for `a@b`.{container}"));
            assert!(!site.owner_is_local);
            assert_eq!(site.path[0].position, 0);
        }

        let local_sites: Vec<_> = sites
            .expressions
            .values()
            .filter(|site| site.owner.starts_with("local@"))
            .collect();
        assert_eq!(local_sites.len(), 2);
        assert!(local_sites.iter().all(|site| site.owner_is_local));

        let anon_site = sites
            .expressions
            .values()
            .find(|site| site.owner.starts_with("anonymous@"))
            .expect("missing anonymous object lambda site");
        assert!(anon_site.owner_is_local);
    }
}
