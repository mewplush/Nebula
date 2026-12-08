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
            // Módulos da stdlib (rustneb/stdlib) resolvem via NEB_STDLIB nos testes.
            cmd.env("NEB_STDLIB", Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib"));
            // `neb` resolvel no PATH dos filhos (testes de Processo).
            if let Some(exe_dir) = Path::new(NEB_BIN).parent() {
                let mut partes: Vec<std::path::PathBuf> = vec![exe_dir.to_path_buf()];
                if let Some(atual) = std::env::var_os("PATH") {
                    partes.extend(std::env::split_paths(&atual));
                }
                if let Ok(novo_path) = std::env::join_paths(partes) {
                    cmd.env("PATH", novo_path);
                }
            }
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
            // testes de arquivo escrevem temporários: limpa depois
            let _ = fs::remove_file(test_dir.join("_tmp_saida.txt"));
            let _ = fs::remove_file(test_dir.join("_tmp_bytes.bin"));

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
fn parser_recovery_returns_partial_ast() {
    // Stage 9.1: recuperação produz AST parcial e diagnósticos múltiplos.
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/test_parser_recovery.neb");
    let display = "tests/test_parser_recovery.neb";
    let out = Command::new(NEB_BIN)
        .args(["dump-ast", display, "--recover"])
        .output()
        .expect("run neb dump-ast --recover");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(stdout.starts_with("(modulo "), "dump parcial: {}", stdout);
    assert!(stdout.contains("(erro @2:11)"), "nó de erro presente: {}", stdout);
    assert!(stdout.contains("(decl y"), "declaração após o erro presente: {}", stdout);
    assert!(stderr.contains("Expressão inesperada: RParen"), "diagnóstico: {}", stderr);
    let _ = f;
}

#[test]
fn check_goldens() {
    let test_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut files: Vec<_> = fs::read_dir(&test_dir).expect("read tests")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "neb").unwrap_or(false)
            && p.file_stem().and_then(|s| s.to_str()).map(|s| s.starts_with("check_")).unwrap_or(false))
        .collect();
    files.sort();
    assert!(!files.is_empty());
    for f in &files {
        let display = format!("tests/{}", f.file_name().unwrap().to_string_lossy());
        let out = Command::new(NEB_BIN).args(["check"]).arg(&display).output().expect("run neb check");
        let combined = if out.status.success() {
            String::from_utf8_lossy(&out.stdout).to_string()
        } else {
            String::from_utf8_lossy(&out.stderr).to_string()
        };
        let expected = fs::read_to_string(f.with_extension("out")).expect("read check .out");
        assert_eq!(
            combined.replace("\r\n", "\n").trim_end(),
            expected.replace("\r\n", "\n").trim_end(),
            "check mismatch for {}", display
        );
    }
}

#[test]
fn fmt_goldens() {
    let test_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut files: Vec<_> = fs::read_dir(&test_dir).expect("read tests")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "neb").unwrap_or(false)
            && p.file_stem().and_then(|s| s.to_str()).map(|s| s.starts_with("fmt_")).unwrap_or(false))
        .collect();
    files.sort();
    assert!(!files.is_empty());
    for f in &files {
        let display = format!("tests/{}", f.file_name().unwrap().to_string_lossy());
        let out = Command::new(NEB_BIN).args(["fmt"]).arg(&display).output().expect("run neb fmt");
        assert!(out.status.success(), "fmt failed for {}", display);
        let formatted = String::from_utf8_lossy(&out.stdout).to_string();
        let expected = fs::read_to_string(f.with_extension("out")).expect("read fmt .out");
        assert_eq!(formatted.replace("\r\n", "\n"), expected.replace("\r\n", "\n"), "fmt mismatch for {}", display);
        // idempotência: formatar de novo não muda nada
        let tmp = std::env::temp_dir().join(format!("neb_fmt_idem_{}.neb", f.file_stem().unwrap().to_string_lossy()));
        fs::write(&tmp, &formatted).expect("write tmp");
        let out2 = Command::new(NEB_BIN).args(["fmt"]).arg(&tmp).output().expect("run neb fmt again");
        let _ = fs::remove_file(&tmp);
        assert!(out2.status.success());
        assert_eq!(String::from_utf8_lossy(&out2.stdout), formatted, "fmt not idempotent for {}", display);
    }
}

#[test]
fn neb_test_command() {
    let base = std::env::temp_dir().join(format!("neb_test_smoke_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("mkdir");
    fs::write(base.join("test_ok.neb"), "falar(1 + 1)\n").expect("write ok");
    fs::write(base.join("test_ok.out"), "2\n").expect("write ok out");
    fs::write(base.join("test_ruim.neb"), "falar(9)\n").expect("write ruim");
    fs::write(base.join("test_ruim.out"), "9\n").expect("write ruim out");
    // tudo passando
    let out = Command::new(NEB_BIN).args(["test"]).arg(&base).output().expect("run neb test");
    assert!(out.status.success(), "stdout: {} stderr: {}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let report = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(report.contains("2 passaram, 0 falharam"), "report: {}", report);
    // um teste falhando muda a saída esperada
    fs::write(base.join("test_ruim.out"), "8\n").expect("corrupt out");
    let out2 = Command::new(NEB_BIN).args(["test"]).arg(&base).output().expect("run neb test again");
    assert!(!out2.status.success());
    let report2 = String::from_utf8_lossy(&out2.stdout).to_string();
    assert!(report2.contains("1 passaram, 1 falharam"), "report2: {}", report2);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn escrever_erro_goes_to_stderr() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let out = Command::new(NEB_BIN)
        .args(["run"])
        .arg(dir.join("test_escrever_erro.neb"))
        .output()
        .expect("run neb");
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ok\n");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "erro de teste");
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