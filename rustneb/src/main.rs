use std::io::Read;

fn magic_bytes() -> Vec<u8> {
    // split to avoid the literal appearing in the runner binary itself
    let mut m = b"\0NEBULA_".to_vec();
    m.extend_from_slice(b"EXE_PAYLOAD_V1\0\n");
    m
}

fn main() {
    // Se este executável tiver um payload embutido, executa ele (modo .exe gerado pelo build)
    if let Some((name, src, mods)) = read_embedded_payload() {
        if let Err(e) = rustneb::run_bundled(&name, &src, mods.into_iter().collect()) {
            eprintln!("{}", e);
            std::process::exit(1);
        }
        return;
    }

    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("run") => {
            let rest: Vec<String> = args.collect();
            let use_ir = rest.iter().any(|a| a == "--ir");
            let path = rest.iter().find(|a| !a.starts_with("--")).cloned()
                .unwrap_or_else(|| { eprintln!("Uso: neb run [--ir] <arquivo.neb>"); std::process::exit(1); });
            let src = read_file(&path);
            let result = if use_ir { rustneb::run_ir(&path, &src) } else { rustneb::run(&path, &src) };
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
            if rest.iter().any(|a| a == "--emit-ir") {
                let path = rest.iter().find(|a| !a.starts_with("--")).cloned()
                    .unwrap_or_else(|| { eprintln!("Uso: neb build --emit-ir <arquivo.neb>"); std::process::exit(1); });
                let src = read_file(&path);
                match rustneb::emit_ir(&path, &src) {
                    Ok(text) => { print!("{}", text); return; }
                    Err(e) => { eprintln!("{}", e); std::process::exit(1); }
                }
            }
            let mut iter = rest.into_iter();
            let path = iter.next().unwrap_or_else(|| { eprintln!("Uso: neb build <arquivo.neb> [-o saida.exe]"); std::process::exit(1); });
            let mut out: Option<String> = None;
            while let Some(a) = iter.next() {
                if a == "-o" || a == "--out" {
                    out = iter.next();
                } else if out.is_none() {
                    out = Some(a);
                }
            }
            let src = read_file(&path);
            // valida antes de empacotar
            if let Err(e) = rustneb::check(&path, &src) {
                eprintln!("{}", e);
                std::process::exit(1);
            }
            let out_path = out.unwrap_or_else(|| default_exe_name(&path));
            let mods = match rustneb::collect_modules(&path, &src) {
                Ok(m) => m,
                Err(e) => { eprintln!("{}", e); std::process::exit(1); }
            };
            if let Err(e) = build_exe(&path, &src, &mods, &out_path) {
                eprintln!("Erro ao gerar executável: {}", e);
                std::process::exit(1);
            }
            println!("✔ Executável gerado: {}", out_path);
            println!("  Rode: {}", out_path);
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
            let path = arg_or(&mut args, "Uso: neb check <arquivo.neb>");
            let src = read_file(&path);
            match rustneb::check(&path, &src) {
                Ok(()) => println!("✔ Sem erros de sintaxe"),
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
                let src = read_file(other);
                if let Err(e) = rustneb::run(other, &src) {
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

fn build_exe(source_path: &str, source: &str, mods: &[(String, String)], out_path: &str) -> Result<(), String> {
    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut runner = std::fs::read(&self_exe).map_err(|e| format!("não consegui ler o runner '{}': {}", self_exe.display(), e))?;

    // remove payload anterior se o runner já for um exe empacotado
    if let Some(pos) = find_magic(&runner) {
        runner.truncate(pos);
    }

    let name = std::path::Path::new(source_path)
        .file_name().and_then(|s| s.to_str()).unwrap_or("main.neb");
    let name_bytes = name.as_bytes();
    let src_bytes = source.as_bytes();

    runner.extend_from_slice(&magic_bytes());
    runner.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
    runner.extend_from_slice(name_bytes);
    runner.extend_from_slice(&(src_bytes.len() as u64).to_le_bytes());
    runner.extend_from_slice(src_bytes);
    runner.extend_from_slice(&(mods.len() as u32).to_le_bytes());
    for (m, ms) in mods {
        runner.extend_from_slice(&(m.len() as u32).to_le_bytes());
        runner.extend_from_slice(m.as_bytes());
        runner.extend_from_slice(&(ms.len() as u64).to_le_bytes());
        runner.extend_from_slice(ms.as_bytes());
    }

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

fn read_embedded_payload() -> Option<(String, String, Vec<(String, String)>)> {
    let self_exe = std::env::current_exe().ok()?;
    let mut f = std::fs::File::open(self_exe).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let pos = find_magic(&buf)?;
    parse_payload_at(&buf, pos)
}

fn parse_payload_at(buf: &[u8], pos: usize) -> Option<(String, String, Vec<(String, String)>)> {
    let mut i = pos + magic_bytes().len();
    if i + 4 > buf.len() { return None; }
    let name_len = u32::from_le_bytes(buf[i..i+4].try_into().ok()?) as usize;
    i += 4;
    if i + name_len > buf.len() || name_len == 0 || name_len > 4096 { return None; }
    let name = String::from_utf8(buf[i..i+name_len].to_vec()).ok()?;
    if !name.ends_with(".neb") { return None; }
    i += name_len;
    if i + 8 > buf.len() { return None; }
    let src_len = u64::from_le_bytes(buf[i..i+8].try_into().ok()?) as usize;
    i += 8;
    if i + src_len + 4 > buf.len() { return None; }
    let src = String::from_utf8(buf[i..i+src_len].to_vec()).ok()?;
    i += src_len;
    let n = u32::from_le_bytes(buf[i..i+4].try_into().ok()?) as usize;
    i += 4;
    let mut mods = Vec::new();
    for _ in 0..n {
        if i + 4 > buf.len() { return None; }
        let l = u32::from_le_bytes(buf[i..i+4].try_into().ok()?) as usize; i += 4;
        if i + l > buf.len() { return None; }
        let m = String::from_utf8(buf[i..i+l].to_vec()).ok()?; i += l;
        if i + 8 > buf.len() { return None; }
        let l = u64::from_le_bytes(buf[i..i+8].try_into().ok()?) as usize; i += 8;
        if i + l > buf.len() { return None; }
        mods.push((m, String::from_utf8(buf[i..i+l].to_vec()).ok()?)); i += l;
    }
    if i != buf.len() { return None; }
    Some((name, src, mods))
}

fn find_magic(buf: &[u8]) -> Option<usize> {
    let m = magic_bytes();
    if buf.len() < m.len() { return None; }
    for i in (0..=buf.len() - m.len()).rev() {
        if &buf[i..i + m.len()] == m.as_slice() {
            if parse_payload_at(buf, i).is_some() { return Some(i); }
        }
    }
    None
}

fn print_help() {
    println!("neb — a linguagem Nebula");
    println!();
    println!("Uso:");
    println!("  neb run [--ir] <arquivo.neb>        Executa um programa (a IR é só para teste)");
    println!("  neb build <arquivo.neb> [-o app]   Gera um .exe executável");
    println!("  neb build --emit-ir <arquivo.neb>  Imprime a IR do programa");
    println!("  neb ir <arquivo.neb>               Imprime a IR do programa");
    println!("  neb check <arquivo.neb>            Verifica a sintaxe");
    println!("  neb tokens <arquivo.neb>           Mostra os tokens (debug)");
    println!("  neb <arquivo.neb>                  Atalho para 'run'");
    println!("  neb help                           Mostra esta ajuda");
    println!("  neb version                        Mostra a versão");
    println!();
    println!("Exemplos:");
    println!("  neb run ola.neb");
    println!("  neb build ola.neb -o ola.exe");
    println!("  ./ola.exe");
}