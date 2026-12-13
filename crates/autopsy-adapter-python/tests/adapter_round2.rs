//! Round-2 gaps for `autopsy-adapter-python`: package-dir climbing in
//! the module bridge, dynamic-construct detection (importlib,
//! `__getattr__`, metaclass), and string-aware parameter splitting.

use autopsy_adapter_api::{DynamicConstructKind, LanguageAdapter, ParseContext};
use autopsy_adapter_python::{PythonAdapter, PythonModuleBridge};
use autopsy_domain::{CoverageState, FileUnit};
use std::path::PathBuf;

fn unit(path: &str) -> FileUnit {
    FileUnit {
        path: path.to_string(),
        language: "python".to_string(),
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

#[test]
fn bridge_package_dir_climbs_levels() {
    let bridge = PythonModuleBridge::new(".");
    // Level 1 = the importing file's own package directory.
    assert_eq!(bridge.package_dir("pkg/sub/mod.py", 1), "pkg/sub");
    assert_eq!(bridge.package_dir("pkg/sub/mod.py", 0), "pkg/sub");
    // Level 2 climbs one more; level 3 climbs above the repo-relative
    // root and stops at the empty path instead of panicking.
    assert_eq!(bridge.package_dir("pkg/sub/mod.py", 2), "pkg");
    assert_eq!(bridge.package_dir("pkg/sub/mod.py", 3), "");
    assert_eq!(bridge.package_dir("mod.py", 1), "");
    assert_eq!(bridge.package_dir("mod.py", 5), "");
}

#[test]
fn dynamic_constructs_are_detected_honestly() {
    let adapter = PythonAdapter::new();
    let root = PathBuf::from(".");
    let ctx = ParseContext::new(&root);
    let source = "\
import importlib

class Service(metaclass=ABCMeta):
    def __getattr__(self, name):
        return None

def load(name):
    return importlib.import_module(name)
";
    let parsed = adapter
        .parse(&ctx, &unit("svc.py"), source)
        .expect("parse succeeds");
    let kinds: Vec<DynamicConstructKind> =
        parsed.dynamic_constructs.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&DynamicConstructKind::DynamicImport),
        "importlib detected: {kinds:?}"
    );
    assert!(
        kinds.contains(&DynamicConstructKind::ReflectionOrProxy),
        "metaclass/__getattr__ detected: {kinds:?}"
    );
    let descriptions: Vec<&str> = parsed
        .dynamic_constructs
        .iter()
        .map(|d| d.description.as_str())
        .collect();
    assert!(
        descriptions.iter().any(|d| d.contains("importlib")),
        "{descriptions:?}"
    );
    assert!(
        descriptions.iter().any(|d| d.contains("Metaclass-driven")),
        "{descriptions:?}"
    );
    assert!(
        descriptions.iter().any(|d| d.contains("__getattr__")),
        "{descriptions:?}"
    );
    // A dynamic import caps coverage at Unknown by the honest-coverage rule.
    assert_eq!(parsed.coverage, CoverageState::Unknown);
}

#[test]
fn contracts_split_string_defaults_with_commas() {
    let adapter = PythonAdapter::new();
    let root = PathBuf::from(".");
    let ctx = ParseContext::new(&root);
    let source =
        "def greet(name: str = \"a,b[c]\", punct: str = \"!\") -> str:\n    return name + punct\n";
    let parsed = adapter
        .parse(&ctx, &unit("greet.py"), source)
        .expect("parse succeeds");
    let contracts = adapter.extract_contracts(&parsed).expect("contracts");
    let greet = contracts
        .iter()
        .find(|c| c.owner.to_string().contains("greet"))
        .expect("greet contract");
    assert_eq!(
        greet.inputs.len(),
        2,
        "string commas must not split params: {:?}",
        greet.inputs
    );
    assert!(greet.inputs[0].contains("name"), "{:?}", greet.inputs);
    assert!(greet.inputs[1].contains("punct"), "{:?}", greet.inputs);
    assert_eq!(greet.output.as_deref(), Some("str"));
}
