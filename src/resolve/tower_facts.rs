//! Facts of the receiver tower that depend only on a classifier of the stable federated source.
//!
//! The checker's `fed_source` is the finalized module and the classpath: body-local classifier
//! overlays are unioned by their own selectors, never into it. A fact derived from one classifier
//! of that source therefore cannot change while one checker runs, and is keyed by the classifier
//! itself. No scope address, receiver coordinate or label ever enters a key, so a rebuilt scope
//! reads the same entry its predecessor wrote. The tables are `Arc` and `std::sync` so a checker
//! shared across worker threads reads one memo.

use crate::fx_hash::HashMap;
use crate::types::TypeName;
use std::sync::{Arc, RwLock};

#[derive(Default)]
pub(super) struct TowerFacts {
    dsl_markers: RwLock<HashMap<TypeName, Arc<[TypeName]>>>,
    companions: RwLock<HashMap<TypeName, Arc<[TypeName]>>>,
    enclosing: RwLock<HashMap<TypeName, Arc<[TypeName]>>>,
    /// Names this table in a test, which moves checkers around and cannot use an address.
    #[cfg(test)]
    table: tests::TableId,
}

/// Which table of [`TowerFacts`] a lookup reads.
#[derive(Clone, Copy)]
pub(super) enum TowerFact {
    DslMarkers,
    Companions,
    /// The classifiers lexically enclosing a source class, itself first.
    Enclosing,
}

impl TowerFacts {
    /// The fact `kind` of `classifier`, computed by `compute` the first time it is asked.
    pub(super) fn get_or_compute(
        &self,
        kind: TowerFact,
        classifier: TypeName,
        compute: impl FnOnce() -> Vec<TypeName>,
    ) -> Arc<[TypeName]> {
        let table = match kind {
            TowerFact::DslMarkers => &self.dsl_markers,
            TowerFact::Companions => &self.companions,
            TowerFact::Enclosing => &self.enclosing,
        };
        if let Some(hit) = table.read().expect("tower facts lock").get(&classifier) {
            #[cfg(test)]
            tests::HITS.with(|hits| hits.set(hits.get() + 1));
            return hit.clone();
        }
        #[cfg(test)]
        tests::COMPUTED.with(|computed| {
            computed
                .borrow_mut()
                .push((tower_fact_id(kind), classifier, self.table.0))
        });
        let fact: Arc<[TypeName]> = compute().into();
        table
            .write()
            .expect("tower facts lock")
            .entry(classifier)
            .or_insert(fact)
            .clone()
    }
}

#[cfg(test)]
fn tower_fact_id(kind: TowerFact) -> u8 {
    match kind {
        TowerFact::DslMarkers => 0,
        TowerFact::Companions => 1,
        TowerFact::Enclosing => 2,
    }
}

#[cfg(test)]
mod tests {
    use crate::types::TypeName;

    static NEXT_TABLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    pub(super) struct TableId(pub(super) usize);

    impl Default for TableId {
        fn default() -> Self {
            Self(NEXT_TABLE.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
        }
    }

    thread_local! {
        pub(super) static HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(super) static COMPUTED: std::cell::RefCell<Vec<(u8, TypeName, usize)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    fn checked_computations(source: &str) -> Vec<(u8, TypeName, usize)> {
        use crate::features::Session;
        use crate::source::SourceInput;
        COMPUTED.with(|computed| computed.borrow_mut().clear());
        HITS.with(|hits| hits.set(0));
        let inputs = [SourceInput::kotlin(source).with_file_stem("TowerFacts")];
        let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(
            crate::toolchain::jvm_classpath_jars_for(source),
        ));
        let mut diagnostics = crate::diag::DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &inputs,
            crate::frontend::PlatformProvider::jvm(Box::new(
                crate::jvm::jvm_libraries::JvmLibraries::new(classpath)
                    .expect("JVM provider initialization"),
            )),
            &Session::default(),
            &mut diagnostics,
        );
        let _ = crate::compiler::check_frontend_only(analysis, &mut diagnostics);
        assert!(diagnostics.diags.is_empty());
        COMPUTED.with(|computed| computed.borrow().clone())
    }

    #[test]
    fn each_classifier_fact_is_computed_once_however_often_the_tower_is_asked() {
        let source = r#"@DslMarker annotation class Dsl

@Dsl
open class Base {
    companion object {
        fun shared() = 1
    }
}

class Derived : Base() {
    class Nested {
        fun inside() = Derived().first()
    }

    fun first() = shared() + shared()
    fun second() = shared()
    fun third(block: Derived.() -> Int) = block()
    fun fourth() = third { first() + second() }
}
"#;
        let computed = checked_computations(source);
        assert!(!computed.is_empty(), "the tower asked for no fact");
        assert!(
            computed.iter().any(|(kind, _, _)| *kind == 2),
            "the lexical enclosing classifiers of an owner are not memoized"
        );
        let distinct = computed
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(computed.len(), distinct.len(), "a fact was computed twice");
        assert!(
            HITS.with(std::cell::Cell::get) > computed.len(),
            "repeated tower queries must reuse the memoized facts"
        );
    }
}
