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
use crate::lifting_provenance::{LiftingCallableKind, LiftingOwner};

/// The counters of one file, carried across its declaration units.
#[derive(Default)]
pub(super) struct LiftingCounters {
    /// The next source position of each sequence.
    sequences: HashMap<(LiftingOwner, Option<String>), u32>,
    /// The next ordinal of each lexical owner's local delegated properties.
    delegated_locals: HashMap<LiftingOwner, u32>,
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
    owner: LiftingOwner,
    container: String,
    path: Vec<LiftingStep>,
    in_parameter_default: bool,
}

impl Scope {
    fn new(owner: &LiftingOwner, container: impl Into<String>) -> Self {
        Self {
            owner: owner.clone(),
            container: container.into(),
            path: Vec::new(),
            in_parameter_default: false,
        }
    }
}

/// One member of a classifier body that can write a lifted callable.
enum Member<'a> {
    Expr(ExprId, Scope),
    Property(&'a PropDecl),
    Constructor(&'a crate::ast::SecondaryCtor),
    Method(&'a FunDecl),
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
    /// Where the class member being walked is written.
    member_start: u32,
    /// Each local delegated property walked, with its lexical owner.
    local_delegate_owners: Vec<(StmtId, LiftingOwner)>,
}

/// Record the lifting site of every lambda, `::` reference and local function `file` declares.
pub(super) fn record(file: &File, counters: &mut LiftingCounters) -> LiftingSites {
    let mut walker = Walker {
        file,
        counters,
        sites: LiftingSites::default(),
        visited_exprs: HashSet::default(),
        visited_nested_classifiers: HashSet::default(),
        member_start: 0,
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
            Decl::Fun(function) => walker.function(function, &LiftingOwner::File),
            Decl::Property(property) => walker.property(property, &LiftingOwner::File),
            Decl::Class(class) => {
                let owner = LiftingOwner::Class(class.name.as_str().into());
                walker.class_body(class, &owner, false);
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

    /// `scope` extended by the next position of its sequence.
    fn next(&mut self, scope: &Scope, kind: LiftingCallableKind, name: Option<&str>) -> Scope {
        let container = (!scope.owner.numbers_as_a_whole()).then(|| scope.container.clone());
        let counter = self
            .counters
            .sequences
            .entry((scope.owner.clone(), container))
            .or_insert(0);
        let position = *counter;
        *counter += 1;
        let mut path = scope.path.clone();
        path.push(LiftingStep {
            kind,
            name: name.map(str::to_string),
            position,
        });
        Scope {
            owner: scope.owner.clone(),
            container: scope.container.clone(),
            path,
            in_parameter_default: scope.in_parameter_default,
        }
    }

    fn site(&self, scope: &Scope) -> LiftingSite {
        LiftingSite {
            owner: scope.owner.clone(),
            container: scope.container.clone(),
            path: scope.path.clone(),
            in_parameter_default: scope.in_parameter_default,
            member_start: self.member_start,
        }
    }

    fn function(&mut self, function: &FunDecl, owner: &LiftingOwner) {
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

    fn property(&mut self, property: &PropDecl, owner: &LiftingOwner) {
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
    fn class_body(&mut self, class: &ClassDecl, owner: &LiftingOwner, anonymous: bool) {
        let file = self.file;
        let initializer = Scope::new(owner, "<init>");
        let written = |expression: ExprId| file.expr_spans[expression.0 as usize].lo;
        let mut members = Vec::new();
        for default in class.props.iter().filter_map(|parameter| parameter.default) {
            members.push((written(default), Member::Expr(default, initializer.clone())));
        }
        if !anonymous {
            for &argument in &class.base_args {
                members.push((
                    written(argument),
                    Member::Expr(argument, initializer.clone()),
                ));
            }
        }
        for (index, delegation) in class.interface_delegations.iter().enumerate() {
            let scope = Scope::new(owner, format!("$$delegate_{index}"));
            members.push((
                written(delegation.value),
                Member::Expr(delegation.value, scope),
            ));
        }
        for entry in &class.enum_entries {
            let has_body = !self.file.enum_entry_methods(entry).is_empty()
                || !self.file.enum_entry_properties(entry).is_empty()
                || !self.file.enum_entry_init_order(entry).is_empty();
            // An entry with a body is its own class, whose constructor evaluates the entry's
            // arguments, so kotlinc numbers them there, ahead of the entry's initializers.
            if has_body {
                let entry_owner = Self::entry_owner(owner, &entry.name);
                let entry_initializer = Scope::new(&entry_owner, "<init>");
                for argument in &entry.args {
                    self.expr(*argument, &entry_initializer);
                }
                self.initializers(
                    self.file.enum_entry_init_order(entry),
                    self.file.enum_entry_properties(entry),
                    &entry_owner,
                );
                for method in self.file.enum_entry_methods(entry) {
                    self.function(method, &entry_owner);
                }
            } else {
                for &argument in &entry.args {
                    members.push((
                        written(argument),
                        Member::Expr(argument, initializer.clone()),
                    ));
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
                    let start = written(*block);
                    while let Some(constructor) =
                        constructors.next_if(|constructor| constructor.span.lo < start)
                    {
                        members.push((constructor.span.lo, Member::Constructor(constructor)));
                    }
                    members.push((start, Member::Expr(*block, initializer.clone())));
                }
                ClassInit::PropInit(index) => {
                    let property = &class.body_props[*index];
                    members.push((property.span.lo, Member::Property(property)));
                }
            }
        }
        for constructor in constructors {
            members.push((constructor.span.lo, Member::Constructor(constructor)));
        }
        for property in Self::uninitialized_properties(&class.init_order, &class.body_props) {
            members.push((property.span.lo, Member::Property(property)));
        }
        for method in &class.methods {
            members.push((method.span.lo, Member::Method(method)));
        }
        // One numbering across the members runs in source order.
        if owner.numbers_as_a_whole() {
            members.sort_by_key(|&(start, _)| start);
        }
        let enclosing = self.member_start;
        for (start, member) in members {
            self.member_start = start;
            match member {
                Member::Expr(expression, scope) => self.expr(expression, &scope),
                Member::Property(property) => self.property(property, owner),
                Member::Constructor(constructor) => {
                    self.secondary_constructor(constructor, &initializer)
                }
                Member::Method(method) => self.function(method, owner),
            }
        }
        self.member_start = enclosing;
    }

    /// The owner of an enum entry's body, within its enum's owner.
    fn entry_owner(owner: &LiftingOwner, entry: &str) -> LiftingOwner {
        // Only a named classifier may be an enum. The walk runs before a local one is rejected,
        // and its entries then stay with the owner the file is rejected under.
        let LiftingOwner::Class(class) = owner else {
            return owner.clone();
        };
        LiftingOwner::Class(format!("{class}.{entry}").into())
    }

    fn initializers(&mut self, order: &[ClassInit], properties: &[PropDecl], owner: &LiftingOwner) {
        let initializer = Scope::new(owner, "<init>");
        for step in order {
            match step {
                ClassInit::Block(block) => self.expr(*block, &initializer),
                ClassInit::PropInit(index) => self.property(&properties[*index], owner),
            }
        }
        for property in Self::uninitialized_properties(order, properties) {
            self.property(property, owner);
        }
    }

    /// An interface or computed member property initializes nothing in `order`, yet its getter and
    /// setter bodies still declare local callables that need lifting sites.
    fn uninitialized_properties<'p>(
        order: &'p [ClassInit],
        properties: &'p [PropDecl],
    ) -> impl Iterator<Item = &'p PropDecl> {
        properties
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                !order.iter().any(
                    |step| matches!(step, ClassInit::PropInit(initialized) if initialized == index),
                )
            })
            .map(|(_, property)| property)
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
                let own = self.next(scope, LiftingCallableKind::Lambda, None);
                self.sites.expressions.insert(expression.0, self.site(&own));
                self.expr(*body, &own);
            }
            Expr::CallableRef { receiver, .. } => {
                if let Some(receiver) = *receiver {
                    self.expr(receiver, scope);
                }
                let own = self.next(scope, LiftingCallableKind::CallableReference, None);
                self.sites.expressions.insert(expression.0, self.site(&own));
            }
            Expr::Call { .. } if file.anonymous_object_classes.contains_key(&expression) => {
                let declaration = file.anonymous_object_classes[&expression];
                let Decl::Class(class) = file.decl(declaration) else {
                    return;
                };
                for argument in &class.base_args {
                    self.expr(*argument, scope);
                }
                let written = file.expr_spans[expression.0 as usize].lo;
                let owner = LiftingOwner::AnonymousObject(written);
                self.class_body(class, &owner, true);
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
                let owner = LiftingOwner::LocalClass(class.name_span.lo);
                self.class_body(class, &owner, false);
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
                );
                self.sites
                    .local_functions
                    .insert(statement, self.site(&own));
                self.function_body(function, &own);
            }
            Stmt::LocalDelegate {
                is_var, delegate, ..
            } => {
                self.expr(*delegate, scope);
                // Its accessors are local functions without a source name.
                let accessors = if *is_var { 2 } else { 1 };
                let accessors = (0..accessors)
                    .map(|_| {
                        let own = self.next(
                            scope,
                            LiftingCallableKind::LocalDelegatedPropertyAccessor,
                            None,
                        );
                        self.site(&own)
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
                        let written = file.stmt_spans[statement.0 as usize].lo;
                        let owner = LiftingOwner::LocalClass(written);
                        self.class_body(hoisted, &owner, false);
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
            .find(|site| {
                site.owner == LiftingOwner::Class("Api".into()) && site.container == "<get-action>"
            })
            .expect("interface property getter lambda must receive a lifting site");
        assert_eq!(getter_lambda.path.len(), 1);

        let setter_local = sites
            .local_functions
            .values()
            .find(|site| {
                site.owner == LiftingOwner::Class("Api".into()) && site.container == "<set-sink>"
            })
            .expect("interface property setter local function must receive a lifting site");
        assert_eq!(setter_local.path[0].name.as_deref(), Some("format"));

        let setter_lambda = sites
            .expressions
            .values()
            .find(|site| {
                site.owner == LiftingOwner::Class("Api".into()) && site.container == "<set-sink>"
            })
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
                .find(|site| {
                    site.owner == LiftingOwner::Class("a@b".into()) && site.container == container
                })
                .unwrap_or_else(|| panic!("missing lambda site for `a@b`.{container}"));
            assert!(!site.owner.numbers_as_a_whole());
            assert_eq!(site.path[0].position, 0);
        }

        let local_sites: Vec<_> = sites
            .expressions
            .values()
            .filter(|site| matches!(site.owner, LiftingOwner::LocalClass(_)))
            .collect();
        assert_eq!(local_sites.len(), 2);
        assert!(local_sites
            .iter()
            .all(|site| site.owner.numbers_as_a_whole()));

        let anon_site = sites
            .expressions
            .values()
            .find(|site| matches!(site.owner, LiftingOwner::AnonymousObject(_)))
            .expect("missing anonymous object lambda site");
        assert!(anon_site.owner.numbers_as_a_whole());
    }
}
