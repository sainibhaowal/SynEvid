//! Chaos test: Generated code, eval, dynamic imports

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_dynamic_imports() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(
        repo_path.join("src/dynamic.ts"),
        r#"
async function loadModule() {
    const module = await import('./other');
    return module.default();
}
"#,
    )
    .unwrap();
    fs::write(
        repo_path.join("src/other.ts"),
        r#"
export default function other() { return 42; }
"#,
    )
    .unwrap();
    fs::write(
        repo_path.join("package.json"),
        r#"
{
  "name": "dynamic_test",
  "version": "1.0.0"
}
"#,
    )
    .unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "baseline".to_string(),
        repo_path.to_string_lossy().to_string(),
    ];
    let code = run_cli(&args);
    assert!(code == 0 || code == 3 || code == 4);
}

#[tokio::test]
async fn test_eval_handling() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();

    fs::write(
        repo_path.join("eval.js"),
        r#"
function test() {
    return eval("1 + 1");
}
"#,
    )
    .unwrap();
    fs::write(
        repo_path.join("package.json"),
        r#"
{
  "name": "eval_test",
  "version": "1.0.0"
}
"#,
    )
    .unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "baseline".to_string(),
        repo_path.to_string_lossy().to_string(),
    ];
    let code = run_cli(&args);
    assert!(code == 0 || code == 3 || code == 4);
}
