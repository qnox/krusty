//! The durable group keys kotlinc's `DurableFunctionKeyTransformer` derives from a declaration's
//! place in its file, and the package hash its source information names a file by.

/// Java's `String.hashCode` over `text`'s UTF-16 code units.
pub(super) fn java_string_hash(text: &str) -> i32 {
    text.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// Kotlin's `Int.toString(radix)`: lowercase digits, a leading `-` for a negative value.
pub(super) fn radix_string(value: i32, radix: u32) -> String {
    let mut magnitude = i64::from(value).unsigned_abs();
    if magnitude == 0 {
        return "0".to_string();
    }
    let mut digits = Vec::new();
    while magnitude > 0 {
        let digit = (magnitude % u64::from(radix)) as u32;
        digits.push(char::from_digit(digit, radix).expect("a digit below the radix"));
        magnitude /= u64::from(radix);
    }
    if value < 0 {
        digits.push('-');
    }
    digits.into_iter().rev().collect()
}

/// `IrFunction.packageHash()`: the package name folded as `hash * 31 + char`, made non-negative
/// with Kotlin's `absoluteValue` (which leaves `Int.MIN_VALUE` as it is); `0` for the root package.
pub(super) fn package_hash(package: &str) -> i32 {
    package
        .chars()
        .fold(0i32, |hash, character| {
            hash.wrapping_mul(31).wrapping_add(character as i32)
        })
        .wrapping_abs()
}

/// The key of the source-information markers around a composable lambda an inline call places in
/// its caller: the lambda's own key combined with where its statements begin and end, in UTF-16
/// units from the lambda's start, and a constant kotlinc adds last.
pub(super) fn placed_lambda_marker_key(lambda_key: i32, first: i32, last: i32) -> i32 {
    lambda_key
        .wrapping_mul(31)
        .wrapping_add(first)
        .wrapping_mul(31)
        .wrapping_add(last)
        .wrapping_mul(31)
        .wrapping_add(3)
}

/// One declaration's place on the durable key path, innermost first, as `DurableKeyVisitor`
/// prints it: `fun-<signature>` under the package and file scopes.
pub(super) struct KeyPath<'a> {
    /// `IrSimpleFunction.signatureString()`: `[Receiver.]name(Param,…)Result`, each type by its
    /// classifier's simple name.
    pub signature: &'a str,
    /// The file's package as a dotted name; empty for the root package.
    pub package: &'a str,
    /// The file's simple name (`a.kt`).
    pub file_name: &'a str,
    /// The path of the composable lambda this scope is the body of, which the declarations in the
    /// body extend: a lambda nested in a lambda is keyed under the outer lambda's whole path.
    pub within: Option<&'a str>,
    /// The simple name of the top-level class the function is a member of, which the path names
    /// between the function and the package.
    pub class: Option<&'a str>,
    /// The property whose getter the function is: kotlinc enters `get` and `val-<name>` between
    /// the function and the class or package.
    pub property: Option<&'a str>,
}

impl KeyPath<'_> {
    /// The key string the transformer hashes.
    pub(super) fn path(&self) -> String {
        if let Some(within) = self.within {
            return within.to_string();
        }
        let class = self
            .class
            .map(|class| format!("/class-{class}"))
            .unwrap_or_default();
        // kotlinc names the package of a file without one `<root>`.
        let package = if self.package.is_empty() {
            "<root>"
        } else {
            self.package
        };
        let property = self
            .property
            .map(|property| format!("/get/val-{property}"))
            .unwrap_or_default();
        format!(
            "fun-{}{property}{class}/pkg-{package}/file-{}",
            self.signature, self.file_name
        )
    }

    /// The group key: the path's Java hash.
    pub(super) fn key(&self) -> i32 {
        java_string_hash(&self.path())
    }

    /// The initializer of a directly declared local is nested in its `val-<name>` scope.
    pub(super) fn local_lambda_path(&self, lambda: &str, name: &str) -> String {
        format!("fun-{lambda}/val-{name}/{}", self.path())
    }

    /// The key of a composable lambda passed as argument `argument` of a call of `callee` in this
    /// declaration's body: its path enters the call, then the argument, then the lambda. `sibling`
    /// numbers the calls of `callee` the body made before this one, which `DurableKeyVisitor` keys
    /// apart as `call-<callee>:<n>`.
    pub(super) fn lambda_key(
        &self,
        lambda: &str,
        callee: &str,
        sibling: u32,
        argument: u32,
        variable: Option<&str>,
    ) -> i32 {
        java_string_hash(&self.lambda_path(lambda, callee, sibling, argument, variable))
    }

    /// The key of a composable lambda a function returns: kotlinc enters no scope between the
    /// function and the lambda, so its path is the lambda's signature under the function's.
    pub(super) fn returned_lambda_key(&self, lambda: &str) -> i32 {
        java_string_hash(&self.returned_lambda_path(lambda))
    }

    /// The path `returned_lambda_key` hashes, which the declarations in the lambda extend.
    pub(super) fn returned_lambda_path(&self, lambda: &str) -> String {
        format!("fun-{lambda}/{}", self.path())
    }

    /// The path `lambda_key` hashes, which the declarations in the lambda extend.
    pub(super) fn lambda_path(
        &self,
        lambda: &str,
        callee: &str,
        sibling: u32,
        argument: u32,
        variable: Option<&str>,
    ) -> String {
        let call = match sibling {
            0 => format!("call-{callee}"),
            n => format!("call-{callee}:{n}"),
        };
        // A call that initializes a local is entered under the local (`DurableKeyTransformer`'s
        // `visitVariable`), which makes it the only child of its own scope.
        let variable = variable.map_or_else(String::new, |name| format!("/val-{name}"));
        format!(
            "fun-{lambda}/arg-{argument}/{call}{variable}/{}",
            self.path()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The replace-group keys kotlinc 2.5.0 emits for the shared local callback fixture.
    #[test]
    fn local_lambda_keys_match_kotlinc() {
        let box_body = KeyPath {
            signature: "box()String",
            package: "",
            file_name: "main.kt",
            within: None,
            class: None,
            property: None,
        };
        let content_path = box_body.lambda_path("$anonymous$()Unit", "setContent", 0, 0, None);
        let content_body = KeyPath {
            within: Some(&content_path),
            ..box_body
        };
        assert_eq!(
            java_string_hash(&content_body.local_lambda_path("$anonymous$()String", "first")),
            1884725956
        );
        assert_eq!(
            java_string_hash(&content_body.local_lambda_path("$anonymous$(Int)String", "second")),
            1778432825
        );
    }

    /// Keys kotlinc 2.4.21's Compose plugin emitted for these declarations.
    #[test]
    fn function_keys_match_kotlinc() {
        let key = |signature, package, file_name| {
            KeyPath {
                signature,
                package,
                file_name,
                within: None,
                class: None,
                property: None,
            }
            .key()
        };
        assert_eq!(key("Greeting(String)Unit", "demo", "a.kt"), 1219023440);
        assert_eq!(key("A()Unit", "demo", "a.kt"), 2014676179);
        assert_eq!(key("B()Unit", "demo", "a.kt"), 2045695986);
    }

    /// Keys kotlinc 2.4.21's Compose plugin gave the two lambdas `Card(title: String)` in package
    /// `probe` passes to its first and second call of `Box`.
    #[test]
    fn lambda_keys_match_kotlinc() {
        let card = KeyPath {
            signature: "Card(String)Unit",
            package: "probe",
            file_name: "Probe.kt",
            within: None,
            class: None,
            property: None,
        };
        assert_eq!(
            card.lambda_key("$anonymous$()Unit", "Box", 0, 0, None),
            -300906309
        );
        assert_eq!(
            card.lambda_key("$anonymous$()Unit", "Box", 1, 0, None),
            -1215453532
        );
    }

    /// Keys kotlinc 2.5.0's Compose plugin gave the lambda `makeContent(text: String):
    /// @Composable () -> Unit = { Mark(text) }` returns, in a file of the root package.
    #[test]
    fn a_returned_lambda_is_keyed_under_its_function() {
        let make_content = KeyPath {
            signature: "makeContent(String)ComposableFunction0",
            package: "",
            file_name: "Lib.kt",
            within: None,
            class: None,
            property: None,
        };
        assert_eq!(
            make_content.returned_lambda_key("$anonymous$()Unit"),
            2051144105
        );
    }

    /// The key kotlinc 2.5.0 gave the lambda `val propertyContent: @Composable () -> Unit
    /// get() = { Mark("getter") }` returns, in a file of the root package.
    #[test]
    fn a_lambda_returned_by_a_getter_is_keyed_under_its_property() {
        let getter = KeyPath {
            signature: "$get-propertyContent$()ComposableFunction0",
            package: "",
            file_name: "Lib.kt",
            within: None,
            class: None,
            property: Some("propertyContent"),
        };
        assert_eq!(getter.returned_lambda_key("$anonymous$()Unit"), -1334881766);
    }

    /// The key kotlinc 2.4.21 gave a lambda with a receiver passed to `Box`: its signature leads
    /// with the receiver's type.
    #[test]
    fn a_lambda_with_a_receiver_is_keyed_by_it() {
        let screen = KeyPath {
            signature: "Screen()Unit",
            package: "screens",
            file_name: "receiverLambdas.kt",
            within: None,
            class: None,
            property: None,
        };
        assert_eq!(
            screen.lambda_key("String.$anonymous$()Unit", "Box", 0, 0, None),
            -1501324879
        );
    }

    /// Keys kotlinc 2.4.21 gave the markers around `{ Leaf(1) }` placed by a call in
    /// `Screen()` of `app/a.kt`: `Leaf(1)` runs from offset 2 to 9 of the lambda.
    #[test]
    fn placed_lambda_markers_are_keyed_as_kotlinc_does() {
        let screen = KeyPath {
            signature: "Screen()Unit",
            package: "app",
            file_name: "a.kt",
            within: None,
            class: None,
            property: None,
        };
        let marker = |lambda, callee, sibling| {
            placed_lambda_marker_key(screen.lambda_key(lambda, callee, sibling, 0, None), 2, 9)
        };
        assert_eq!(marker("Sc.$anonymous$()Unit", "Rcv", 0), 164465008);
        assert_eq!(marker("$anonymous$()Unit", "Plain", 0), -1634122829);
        assert_eq!(marker("Sc.$anonymous$()Unit", "Rcv", 1), 2088493223);
    }

    /// The key kotlinc 2.4.21 gave `Greeting(String)Unit` of the root package's `a.kt`.
    #[test]
    fn the_root_package_is_keyed_as_root() {
        let key = KeyPath {
            signature: "Greeting(String)Unit",
            package: "",
            file_name: "a.kt",
            within: None,
            class: None,
            property: None,
        };
        assert_eq!(key.path(), "fun-Greeting(String)Unit/pkg-<root>/file-a.kt");
    }

    #[test]
    fn package_hash_names_the_file_as_kotlinc_does() {
        assert_eq!(radix_string(package_hash("demo"), 36), "1u09v");
        assert_eq!(package_hash(""), 0);
    }

    #[test]
    fn radix_string_spells_negative_values_with_a_sign() {
        assert_eq!(radix_string(-35, 36), "-z");
        assert_eq!(radix_string(i32::MIN, 36), "-zik0zk");
    }
}
