// Integration tests for Nebula language
// Runs all test_*.neb files and compares output with test_*.out

use std::fs;
use std::path::Path;
use std::process::Command;

const NEB_BIN: &str = env!("CARGO_BIN_EXE_neb");

#[test]
fn run_all_tests() {
    let (passed, failed) = check_all("interp");
    println!("\nPassed: {}, Failed: {}", passed, failed.len());
    assert!(failed.is_empty(), "{} test(s) failed: {:?}", failed.len(), failed);
}

#[test]
fn ir_run_all_tests() {
    let (passed, failed) = check_all("ir");
    println!("\nIR Passed: {}, Failed: {}", passed, failed.len());
    assert!(failed.is_empty(), "{} IR test(s) failed: {:?}", failed.len(), failed);
}

#[test]
fn vm_run_all_tests() {
    let (passed, failed) = check_all("vm");
    println!("\nVM Passed: {}, Failed: {}", passed, failed.len());
    assert!(failed.is_empty(), "{} VM test(s) failed: {:?}", failed.len(), failed);
}

#[test]
fn native_run_all_tests() {
    let (passed, failed) = check_all("native");
    println!("\nNative Passed: {}, Failed: {}", passed, failed.len());
    assert!(failed.is_empty(), "{} native test(s) failed: {:?}", failed.len(), failed);
}

fn check_all(mode: &str) -> (usize, Vec<String>) {
    let test_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut failed = Vec::new();
    let mut passed = 0;

    let mut entries: Vec<_> = fs::read_dir(&test_dir)
        .expect("read tests dir")
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("neb") {
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap();
            if !name.starts_with("test_") { continue; }

            let out_path = path.with_extension("out");
            let expected = if out_path.exists() {
                fs::read_to_string(&out_path).expect("read .out")
            } else {
                String::new()
            };

            let mut cmd = Command::new(NEB_BIN);
            cmd.arg("run");
            match mode {
                "ir" => { cmd.arg("--ir"); }
                "interp" => { cmd.arg("--interp"); }
                "vm" => { cmd.args(["--backend", "vm"]); }
                _ => {} // "native" é o padrão
            }
            let output = cmd
                .arg(&path)
                .output()
                .expect("run neb");
            // test_stdlib_files escreve um arquivo temporário: limpa depois
            let _ = fs::remove_file(test_dir.join("_tmp_saida.txt"));

            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            let combined = if output.status.success() { stdout } else { stderr };

            // Normalize line endings and (absolute) file paths in messages
            let abs = path.to_string_lossy().to_string();
            let abs_dir = test_dir.to_string_lossy().to_string();
            let rel = format!("tests/{}", path.file_name().unwrap().to_string_lossy());
            let norm = |s: String| -> String {
                s.replace("\r\n", "\n")
                    .replace(&abs, &rel)
                    .replace(&abs.replace('\\', "/"), &rel)
                    .replace(&format!("{}\\", abs_dir), "tests\\")
                    .replace(&format!("{}/", abs_dir), "tests/")
                    .replace("tests\\", "tests/")
                    .trim_end()
                    .to_string()
            };
            let combined = norm(combined);
            let expected = norm(expected);

            if combined == expected {
                passed += 1;
                println!("✓ {}", name);
            } else {
                failed.push((name.to_string(), expected.clone(), combined.clone()));
                println!("✗ {}", name);
                println!("  Expected:\n{}", expected.lines().map(|l| format!("    {}", l)).collect::<Vec<_>>().join("\n"));
                println!("  Got:\n{}", combined.lines().map(|l| format!("    {}", l)).collect::<Vec<_>>().join("\n"));
            }
        }
    }

    (passed, failed.into_iter().map(|(n, _, _)| n).collect())
}

// Programas que precisam de controle de processo (env, args, código de saída)
// ficam fora do runner principal acima (sem prefixo test_).

#[test]
fn env_var_is_read() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let out = Command::new(NEB_BIN)
        .args(["run"])
        .arg(dir.join("test_builtin_env.neb"))
        .env("NEB_MEU_SEGREDO", "segredo123")
        .output()
        .expect("run neb");
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "segredo123\n");
}

#[test]
fn argumentos_reaches_program() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let out = Command::new(NEB_BIN)
        .args(["run"])
        .arg(dir.join("prog_argumentos.neb"))
        .args(["meuarg1", "meuarg2"])
        .output()
        .expect("run neb");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(stdout.contains("meuarg1"), "stdout: {}", stdout);
    assert!(stdout.contains("meuarg2"), "stdout: {}", stdout);
}

#[test]
fn sair_sets_exit_code() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let out = Command::new(NEB_BIN)
        .args(["run"])
        .arg(dir.join("prog_sair.neb"))
        .output()
        .expect("run neb");
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "antes\n");
}

#[test]
fn stdlib_search_path() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let prog = std::env::temp_dir().join("neb_stage1_stdlib.neb");
    fs::write(&prog, "importar modmatematica\nfalar(dobro(21))\n").expect("write prog");
    let out = Command::new(NEB_BIN)
        .args(["run"])
        .arg(&prog)
        .env("NEB_STDLIB", &dir)
        .output()
        .expect("run neb");
    let _ = fs::remove_file(&prog);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");
}