use std::io::Read;

fn magic_v1() -> Vec<u8> {
    // split to avoid the literal appearing in the runner binary itself
    let mut m = b"\0NEBULA_".to_vec();
    m.extend_from_slice(b"EXE_PAYLOAD_V1\0\n");
    m
}

fn magic_v2() -> Vec<u8> {
    let mut m = b"\0NEBULA_".to_vec();
    m.extend_from_slice(b"EXE_PAYLOAD_V2\0\n");
    m
}

fn magic_v3() -> Vec<u8> {
    let mut m = b"\0NEBULA_".to_vec();
    m.extend_from_slice(b"EXE_PAYLOAD_V3\0\n");
    m
}

fn fnv1a(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in data {
        h ^= *b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

fn main() {
    // Se este executável tiver um payload v3 (nativo), executa o código nativo dele
    match read_embedded_payload_v3() {
        Ok(Some((_name, section))) => {
            if let Err(e) = rustneb::execute_native_section(&section) {
                eprintln!("{}", e);
                std::process::exit(1);
            }
            return;
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    }
    // Se este executável tiver um payload v2 embutido, executa o bytecode dele
    match read_embedded_payload_v2() {
        Ok(Some((_name, prog))) => {
            if let Err(e) = rustneb::execute_program_bytes(&prog) {
                eprintln!("{}", e);
                std::process::exit(1);
            }
            return;
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    }

    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("run") => {
            let rest: Vec<String> = args.collect();
            let use_ir = rest.iter().any(|a| a == "--ir");
            let use_interp = rest.iter().any(|a| a == "--interp");
            let backend = backend_of(&rest);
            let path = args_backend_stripped(&rest).into_iter().find(|a| !a.starts_with("--"))
                .unwrap_or_else(|| { eprintln!("Uso: neb run [--backend vm] [--interp|--ir] <arquivo.neb>"); std::process::exit(1); });
            let src = read_file(&path);
            let result = if use_ir { rustneb::run_ir(&path, &src) }
                else if use_interp { rustneb::run(&path, &src) }
                else if backend == "vm" { rustneb::run_vm(&path, &src) }
                else { rustneb::run_native(&path, &src) };
            if let Err(e) = result {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        }
        Some("ir") => {
            let path = arg_or(&mut args, "Uso: neb ir <arquivo.neb>");
            let src = read_file(&path);
            match rustneb::emit_ir(&path, &src) {
                Ok(text) => print!("{}", text),
                Err(e) => { eprintln!("{}", e); std::process::exit(1); }
            }
        }
        Some("build") => {
            let rest: Vec<String> = args.collect();
            if rest.iter().any(|a| a == "--emit-asm") {
                let path = args_backend_stripped(&rest).into_iter().find(|a| !a.starts_with("--"))
                    .unwrap_or_else(|| { eprintln!("Uso: neb build --emit-asm <arquivo.neb>"); std::process::exit(1); });
                let src = read_file(&path);
                match rustneb::emit_asm(&path, &src) {
                    Ok(text) => { print!("{}", text); return; }
                    Err(e) => { eprintln!("{}", e); std::process::exit(1); }
                }
            }
            if rest.iter().any(|a| a == "--emit-ir") {
                let path = args_backend_stripped(&rest).into_iter().find(|a| !a.starts_with("--"))
                    .unwrap_or_else(|| { eprintln!("Uso: neb build --emit-ir <arquivo.neb>"); std::process::exit(1); });
                let src = read_file(&path);
                match rustneb::emit_ir(&path, &src) {
                    Ok(text) => { print!("{}", text); return; }
                    Err(e) => { eprintln!("{}", e); std::process::exit(1); }
                }
            }
            let backend = backend_of(&rest);
            let all = args_backend_stripped(&rest);
            let path = all.first().cloned().unwrap_or_else(|| {
                eprintln!("Uso: neb build [--backend vm] <arquivo.neb> [-o saida.exe]");
                std::process::exit(1);
            });
            let mut out: Option<String> = None;
            {
                let mut it = all.iter().skip(1);
                while let Some(a) = it.next() {
                    if a == "-o" || a == "--out" {
                        out = it.next().cloned();
                    } else if out.is_none() {
                        out = Some(a.clone());
                    }
                }
            }
            let src = read_file(&path);
            // valida antes de empacotar
            if let Err(e) = rustneb::check(&path, &src) {
                eprintln!("{}", e);
                std::process::exit(1);
            }
            let out_path = out.unwrap_or_else(|| default_exe_name(&path));
            if backend == "nativo-nebforge" || backend == "linux-nebforge" || backend == "mac-nebforge" {
                let flag = match backend.as_str() {
                    "linux-nebforge" => "--build-linux",
                    "mac-nebforge" => "--build-mac",
                    _ => "--build-native-nebforge",
                };
                let mut cands: Vec<std::path::PathBuf> = Vec::new();
                if let Ok(exe) = std::env::current_exe() {
                    if let Some(d) = exe.parent() {
                        cands.push(d.join("nebforge").join("runprog.neb"));
                    }
                }
                cands.push(std::path::PathBuf::from("nebforge/runprog.neb"));
                cands.push(std::path::PathBuf::from("rustneb/nebforge/runprog.neb"));
                let runprog = cands.iter().find(|c| c.exists()).cloned().unwrap_or_else(|| {
                    eprintln!("Erro: fontes do NebForge não encontradas (nebforge/runprog.neb); instale-as junto ao neb.exe ou rode da raiz do repositório.");
                    std::process::exit(1);
                });
                let me = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("neb"));
                let status = std::process::Command::new(&me)
                    .arg("run").arg(&runprog).arg("--").arg(&path).arg(flag).arg("-o").arg(&out_path)
                    .status();
                match status {
                    Ok(s) if s.success() => {
                        println!("✔ Executável gerado: {}", out_path);
                        println!("  Rode: {}", out_path);
                        std::process::exit(0);
                    }
                    Ok(s) => std::process::exit(s.code().unwrap_or(1)),
                    Err(e) => {
                        eprintln!("Erro ao invocar o NebForge: {}", e);
                        std::process::exit(1);
                    }
                }
            }
            let build_result = if backend == "vm" {
                match rustneb::encode_program_for_file(&path, &src) {
                    Ok((prog_name, prog_bytes)) => build_exe(&prog_name, &prog_bytes, &out_path),
                    Err(e) => Err(e),
                }
            } else {
                match rustneb::build_native_payload(&path, &src) {
                    Ok((prog_name, section)) => build_exe_v3(&prog_name, &section, &out_path),
                    Err(e) => Err(e),
                }
            };
            if let Err(e) = build_result {
                eprintln!("Erro ao gerar executável: {}", e);
                std::process::exit(1);
            }
            println!("✔ Executável gerado: {}", out_path);
            println!("  Rode: {}", out_path);
        }
        Some("fmt") => {
            let rest: Vec<String> = args.collect();
            let write = rest.iter().any(|a| a == "-w" || a == "--write");
            let path = rest.iter().find(|a| !a.starts_with("-")).cloned()
                .unwrap_or_else(|| { eprintln!("Uso: neb fmt [-w] <arquivo.neb>"); std::process::exit(1); });
            let src = read_file(&path);
            match rustneb::format_source(&path, &src) {
                Ok(text) => {
                    if write {
                        if let Err(e) = std::fs::write(&path, &text) {
                            eprintln!("Erro ao escrever '{}': {}", path, e);
                            std::process::exit(1);
                        }
                    } else {
                        print!("{}", text);
                    }
                }
                Err(e) => { eprintln!("{}", e); std::process::exit(1); }
            }
        }
        Some("test") => {
            let dir = args.next().unwrap_or_else(|| ".".to_string());
            let (report, ok) = rustneb::run_tests_in_dir(&dir);
            print!("{}", report);
            if !ok {
                std::process::exit(1);
            }
        }
        Some("dump-ast") => {
            let path = arg_or(&mut args, "Uso: neb dump-ast <arquivo.neb>");
            let src = read_file(&path);
            if args.any(|a| a == "--recover") {
                match rustneb::dump_ast_recovering(&path, &src) {
                    Ok((text, errs)) => {
                        println!("{}", text);
                        for e in &errs { eprintln!("{}", e); }
                    }
                    Err(e) => { eprintln!("{}", e); std::process::exit(1); }
                }
            } else {
                match rustneb::dump_ast(&path, &src) {
                    Ok(text) => println!("{}", text),
                    Err(e) => { eprintln!("{}", e); std::process::exit(1); }
                }
            }
        }
        Some("lsp") => {
            let rest: Vec<String> = args.collect();
            if rest.iter().any(|a| a == "--nebula") {
                // Servidor LSP escrito em Nebula (nebforge/lsp.neb): prefere o
                // executável nativo (neb-lsp.exe, gerado pelo NebForge ao lado
                // deste binário) e cai para o VM via `neb run` se ele não existir.
                let exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("neb"));
                if let Some(dir) = exe.parent() {
                    let nome = if cfg!(windows) { "neb-lsp.exe" } else { "neb-lsp" };
                    let nativo = dir.join(nome);
                    if nativo.exists() {
                        match std::process::Command::new(&nativo).status() {
                            Ok(s) => std::process::exit(s.code().unwrap_or(1)),
                            Err(e) => eprintln!("Aviso: nao consegui iniciar {} ({}); usando o LSP via VM.", nativo.display(), e),
                        }
                    }
                }
                // Servidor LSP escrito em Nebula (nebforge/lsp.neb),
                // executado pelo proprio VM hospedeiro via `neb run`.
                let exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("neb"));
                let mut cands: Vec<std::path::PathBuf> = Vec::new();
                if let Some(d) = exe.parent() {
                    cands.push(d.join("nebforge").join("lsp.neb"));
                }
                cands.push(std::path::PathBuf::from("nebforge/lsp.neb"));
                cands.push(std::path::PathBuf::from("rustneb/nebforge/lsp.neb"));
                let lsp_path = cands.iter().find(|c| c.exists()).cloned().unwrap_or_else(|| {
                    eprintln!("Erro: fontes do LSP em Nebula nao encontradas (nebforge/lsp.neb); rode da raiz do repositorio ou instale-as junto ao neb.exe.");
                    std::process::exit(1);
                });
                let status = std::process::Command::new(&exe)
                    .arg("run").arg(&lsp_path)
                    .status();
                match status {
                    Ok(s) => std::process::exit(s.code().unwrap_or(1)),
                    Err(e) => {
                        eprintln!("Erro ao iniciar o LSP em Nebula: {}", e);
                        std::process::exit(1);
                    }
                }
            }
            nebanalysis::server::serve();
        }
        Some("tokens") => {
            let path = arg_or(&mut args, "Uso: neb tokens <arquivo.neb>");
            let src = read_file(&path);
            match rustneb::lexer::Lexer::new(&path, &src).tokenize() {
                Ok(toks) => { for t in toks { println!("{:?}", t); } }
                Err(e) => { eprintln!("{}", e); std::process::exit(1); }
            }
        }
        Some("check") => {
            let rest: Vec<String> = args.collect();
            let json = rest.iter().any(|a| a == "--format" && rest.get(rest.iter().position(|x| x == a).unwrap() + 1).map(|v| v == "json").unwrap_or(false))
                || rest.iter().any(|a| a == "--json");
            let path = rest.iter().find(|a| !a.starts_with("--") && *a != "json")
                .cloned()
                .unwrap_or_else(|| { eprintln!("Uso: neb check [--format json] <arquivo.neb>"); std::process::exit(1); });
            let src = read_file(&path);
            match rustneb::check_diagnostics(&path, &src) {
                Ok(diags) => {
                    if json {
                        println!("{}", rustneb::check_diagnostics_json(&diags));
                    } else {
                        let mut errors = 0usize;
                        for d in &diags {
                            if d.severity == "erro" {
                                errors += 1;
                                eprintln!("{}", rustneb::format_check_diagnostic(d, &src));
                            } else {
                                println!("{}", rustneb::format_check_diagnostic(d, &src));
                            }
                        }
                        if errors == 0 {
                            let avisos = diags.iter().filter(|d| d.severity != "erro").count();
                            if avisos == 0 {
                                println!("✔ Sem erros");
                            } else {
                                println!("✔ Sem erros ({} aviso(s))", avisos);
                            }
                        } else {
                            eprintln!("✗ {} erro(s), {} aviso(s)", errors, diags.len() - errors);
                            std::process::exit(1);
                        }
                    }
                }
                Err(e) => { eprintln!("{}", e); std::process::exit(1); }
            }
        }
        Some("help") | Some("-h") | Some("--help") | None => {
            print_help();
        }
        Some("version") | Some("-v") | Some("--version") => {
            println!("neb {}", env!("CARGO_PKG_VERSION"));
        }
        Some(other) => {
            if other.ends_with(".neb") || std::path::Path::new(other).exists() {
                let rest: Vec<String> = args.collect();
                let src = read_file(other);
                let result = if rest.iter().any(|a| a == "--ir") { rustneb::run_ir(other, &src) }
                    else if rest.iter().any(|a| a == "--interp") { rustneb::run(other, &src) }
                    else if backend_of(&rest) == "vm" { rustneb::run_vm(other, &src) }
                    else { rustneb::run_native(other, &src) };
                if let Err(e) = result {
                    eprintln!("{}", e);
                    std::process::exit(1);
                }
            } else {
                eprintln!("Comando desconhecido: '{}'. Use: neb help", other);
                std::process::exit(1);
            }
        }
    }
}

/// Valor de --backend (padrão "native").
fn backend_of(args: &[String]) -> String {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--backend" {
            return args.get(i + 1).cloned().unwrap_or_else(|| "native".to_string());
        }
        if let Some(v) = args[i].strip_prefix("--backend=") {
            return v.to_string();
        }
        i += 1;
    }
    "native".to_string()
}

/// Argumentos sem flags --backend (nem o valor dela), para achar caminho e -o.
fn args_backend_stripped(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--backend" {
            i += 2;
            continue;
        }
        if args[i].starts_with("--backend=") {
            i += 1;
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    out
}

fn arg_or(args: &mut impl Iterator<Item = String>, usage: &str) -> String {
    args.next().unwrap_or_else(|| {
        eprintln!("{}", usage);
        std::process::exit(1);
    })
}

fn read_file(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("Erro ao ler '{}': {}", path, e);
        std::process::exit(1);
    })
}

fn default_exe_name(path: &str) -> String {
    let p = std::path::Path::new(path);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("saida");
    let mut out = p.with_file_name(stem);
    out.set_extension("exe");
    out.to_string_lossy().to_string()
}

fn build_exe(name: &str, prog: &[u8], out_path: &str) -> Result<(), String> {
    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut runner = std::fs::read(&self_exe).map_err(|e| format!("não consegui ler o runner '{}': {}", self_exe.display(), e))?;

    // remove payload anterior (v1 ou v2) se o runner já for um exe empacotado.
    // Só trunca numa posição que valida como payload de verdade: a sequência
    // mágica pode aparecer por acidente nos dados do próprio binário.
    strip_old_payload(&mut runner);

    // payload v2: [name_len u32][name][prog_len u64][bytecode]
    let mut payload: Vec<u8> = Vec::new();
    payload.extend_from_slice(&(name.len() as u32).to_le_bytes());
    payload.extend_from_slice(name.as_bytes());
    payload.extend_from_slice(&(prog.len() as u64).to_le_bytes());
    payload.extend_from_slice(prog);

    let version: u32 = 2;
    let mut checked: Vec<u8> = Vec::new();
    checked.extend_from_slice(&version.to_le_bytes());
    checked.extend_from_slice(&payload);
    let checksum = fnv1a(&checked);

    runner.extend_from_slice(&magic_v2());
    runner.extend_from_slice(&version.to_le_bytes());
    runner.extend_from_slice(&checksum.to_le_bytes());
    runner.extend_from_slice(&payload);

    std::fs::write(out_path, &runner).map_err(|e| format!("não consegui escrever '{}': {}", out_path, e))?;

    // no unix, marca como executável
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(out_path).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(out_path, perms).map_err(|e| e.to_string())?;
    }

    Ok(())
}

fn find_last_before(buf: &[u8], needle: &[u8], before: usize) -> Option<usize> {
    let hay = &buf[..before.min(buf.len())];
    if needle.is_empty() || hay.len() < needle.len() { return None; }
    hay.windows(needle.len()).rposition(|w| w == needle)
}

fn strip_old_payload(buf: &mut Vec<u8>) {
    let mut from = buf.len();
    while let Some(pos) = find_last_before(buf, &magic_v3(), from) {
        if parse_payload_v3(buf, pos).is_some() {
            buf.truncate(pos);
            return;
        }
        from = pos;
    }
    let mut from = buf.len();
    while let Some(pos) = find_last_before(buf, &magic_v2(), from) {
        if parse_payload_v2(buf, pos).is_some() {
            buf.truncate(pos);
            return;
        }
        from = pos;
    }
    let mut from = buf.len();
    while let Some(pos) = find_last_before(buf, &magic_v1(), from) {
        if payload_v1_valid(buf, pos) {
            buf.truncate(pos);
            return;
        }
        from = pos;
    }
}

/// Validação estrutural de payload v1 (nome .neb, comprimentos exatos até o fim do arquivo).
fn payload_v1_valid(buf: &[u8], pos: usize) -> bool {
    let mut i = pos + magic_v1().len();
    let rd32 = |buf: &[u8], i: &mut usize| -> Option<u32> {
        if *i + 4 > buf.len() { return None; }
        let v = u32::from_le_bytes(buf[*i..*i + 4].try_into().ok()?);
        *i += 4;
        Some(v)
    };
    let rd64 = |buf: &[u8], i: &mut usize| -> Option<u64> {
        if *i + 8 > buf.len() { return None; }
        let v = u64::from_le_bytes(buf[*i..*i + 8].try_into().ok()?);
        *i += 8;
        Some(v)
    };
    let Some(name_len) = rd32(buf, &mut i) else { return false };
    let name_len = name_len as usize;
    if name_len == 0 || name_len > 4096 || i + name_len > buf.len() { return false; }
    let Ok(name) = std::str::from_utf8(&buf[i..i + name_len]) else { return false };
    if !name.ends_with(".neb") { return false; }
    i += name_len;
    let Some(src_len) = rd64(buf, &mut i) else { return false };
    let src_len = src_len as usize;
    if i + src_len + 4 > buf.len() { return false; }
    i += src_len;
    let Some(n) = rd32(buf, &mut i) else { return false };
    for _ in 0..n {
        let Some(l) = rd32(buf, &mut i) else { return false };
        let l = l as usize;
        if i + l > buf.len() { return false; }
        i += l;
        let Some(l) = rd64(buf, &mut i) else { return false };
        let l = l as usize;
        if i + l > buf.len() { return false; }
        i += l;
    }
    i == buf.len()
}

fn read_embedded_payload_v2() -> Result<Option<(String, Vec<u8>)>, String> {
    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut f = std::fs::File::open(self_exe).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let magic = magic_v2();
    // Procura de trás para frente um payload que valida. A sequência mágica
    // pode aparecer por acidente nos dados do próprio binário; nesses casos
    // (sem versão 2 válida adiante) tratamos como "sem payload".
    let mut from = buf.len();
    let mut saw_version2 = false;
    while let Some(pos) = find_last_before(&buf, &magic, from) {
        let vpos = pos + magic.len();
        if vpos + 4 <= buf.len() && buf[vpos..vpos + 4] == 2u32.to_le_bytes() {
            saw_version2 = true;
        }
        if let Some(parsed) = parse_payload_v2(&buf, pos) {
            return Ok(Some(parsed));
        }
        from = pos;
    }
    if saw_version2 {
        Err("Erro: executável gerado está corrompido (formato ou checksum inválido)".to_string())
    } else {
        Ok(None)
    }
}

fn parse_payload_v2(buf: &[u8], pos: usize) -> Option<(String, Vec<u8>)> {
    let i = pos + magic_v2().len();
    if i + 8 > buf.len() { return None; }
    let version = u32::from_le_bytes(buf[i..i + 4].try_into().ok()?);
    if version != 2 { return None; }
    let checksum = u32::from_le_bytes(buf[i + 4..i + 8].try_into().ok()?);
    let payload = &buf[i + 8..];
    let mut checked: Vec<u8> = Vec::with_capacity(4 + payload.len());
    checked.extend_from_slice(&version.to_le_bytes());
    checked.extend_from_slice(payload);
    if fnv1a(&checked) != checksum { return None; }
    let mut j = 0usize;
    if j + 4 > payload.len() { return None; }
    let name_len = u32::from_le_bytes(payload[j..j + 4].try_into().ok()?) as usize;
    j += 4;
    if name_len == 0 || name_len > 4096 || j + name_len > payload.len() { return None; }
    let name = String::from_utf8(payload[j..j + name_len].to_vec()).ok()?;
    j += name_len;
    if j + 8 > payload.len() { return None; }
    let prog_len = u64::from_le_bytes(payload[j..j + 8].try_into().ok()?) as usize;
    j += 8;
    if j + prog_len != payload.len() { return None; }
    Some((name, payload[j..j + prog_len].to_vec()))
}

fn build_exe_v3(name: &str, section: &[u8], out_path: &str) -> Result<(), String> {
    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut runner = std::fs::read(&self_exe).map_err(|e| format!("não consegui ler o runner '{}': {}", self_exe.display(), e))?;
    strip_old_payload(&mut runner);
    let mut payload: Vec<u8> = Vec::new();
    payload.extend_from_slice(&(name.len() as u32).to_le_bytes());
    payload.extend_from_slice(name.as_bytes());
    payload.extend_from_slice(&(section.len() as u64).to_le_bytes());
    payload.extend_from_slice(section);
    let version: u32 = 3;
    let mut checked: Vec<u8> = Vec::new();
    checked.extend_from_slice(&version.to_le_bytes());
    checked.extend_from_slice(&payload);
    let checksum = fnv1a(&checked);
    runner.extend_from_slice(&magic_v3());
    runner.extend_from_slice(&version.to_le_bytes());
    runner.extend_from_slice(&checksum.to_le_bytes());
    runner.extend_from_slice(&payload);
    std::fs::write(out_path, &runner).map_err(|e| format!("não consegui escrever '{}': {}", out_path, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(out_path).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(out_path, perms).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn parse_payload_v3(buf: &[u8], pos: usize) -> Option<(String, Vec<u8>)> {
    let i = pos + magic_v3().len();
    if i + 8 > buf.len() { return None; }
    let version = u32::from_le_bytes(buf[i..i + 4].try_into().ok()?);
    if version != 3 { return None; }
    let checksum = u32::from_le_bytes(buf[i + 4..i + 8].try_into().ok()?);
    let payload = &buf[i + 8..];
    let mut checked: Vec<u8> = Vec::with_capacity(4 + payload.len());
    checked.extend_from_slice(&version.to_le_bytes());
    checked.extend_from_slice(payload);
    if fnv1a(&checked) != checksum { return None; }
    let mut j = 0usize;
    if j + 4 > payload.len() { return None; }
    let name_len = u32::from_le_bytes(payload[j..j + 4].try_into().ok()?) as usize;
    j += 4;
    if name_len == 0 || name_len > 4096 || j + name_len > payload.len() { return None; }
    let name = String::from_utf8(payload[j..j + name_len].to_vec()).ok()?;
    j += name_len;
    if j + 8 > payload.len() { return None; }
    let sec_len = u64::from_le_bytes(payload[j..j + 8].try_into().ok()?) as usize;
    j += 8;
    if j + sec_len != payload.len() { return None; }
    Some((name, payload[j..j + sec_len].to_vec()))
}

fn read_embedded_payload_v3() -> Result<Option<(String, Vec<u8>)>, String> {
    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut f = std::fs::File::open(self_exe).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let magic = magic_v3();
    let mut from = buf.len();
    let mut saw_version3 = false;
    while let Some(pos) = find_last_before(&buf, &magic, from) {
        let vpos = pos + magic.len();
        if vpos + 4 <= buf.len() && buf[vpos..vpos + 4] == 3u32.to_le_bytes() {
            saw_version3 = true;
        }
        if let Some(parsed) = parse_payload_v3(&buf, pos) {
            return Ok(Some(parsed));
        }
        from = pos;
    }
    if saw_version3 {
        Err("Erro: executável gerado está corrompido (formato ou checksum inválido)".to_string())
    } else {
        Ok(None)
    }
}


fn print_help() {
    println!("neb — a linguagem Nebula");
    println!();
    println!("Uso:");
    println!("  neb run [--backend vm] <arquivo.neb>   Executa um programa (padrão: nativo)");
    println!("  neb build [--backend vm|nativo-nebforge|linux-nebforge|mac-nebforge] <arquivo.neb> [-o app]  Gera um executável");
    println!("  neb build --emit-asm <arquivo.neb>    Mostra o código gerado (CLIF + hex)");
    println!("  neb build --emit-ir <arquivo.neb>  Imprime a IR do programa");
    println!("  neb ir <arquivo.neb>               Imprime a IR do programa");
    println!("  neb check <arquivo.neb>            Verifica a sintaxe (com avisos)");
    println!("  neb fmt [-w] <arquivo.neb>          Formata o programa");
    println!("  neb test [dir]                     Roda os testes do projeto");
    println!("  neb tokens <arquivo.neb>           Mostra os tokens (debug)");
    println!("  neb dump-ast <arquivo.neb>         Imprime a AST (formato canônico)");
    println!("  neb <arquivo.neb>                  Atalho para 'run'");
    println!("  neb help                           Mostra esta ajuda");
    println!("  neb version                        Mostra a versão");
    println!();
    println!("Exemplos:");
    println!("  neb run ola.neb");
    println!("  neb build ola.neb -o ola.exe");
    println!("  ./ola.exe");
}