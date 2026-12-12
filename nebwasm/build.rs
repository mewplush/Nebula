use std::collections::BTreeMap;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let stdlib = manifest.join("..").join("rustneb").join("stdlib");
    let mut arquivos: Vec<(String, PathBuf)> = Vec::new();
    let entradas = std::fs::read_dir(&stdlib).expect("stdlib não encontrado");
    for ent in entradas.flatten() {
        let p = ent.path();
        if p.extension().map(|e| e == "neb").unwrap_or(false) {
            let nome = p.file_stem().unwrap().to_string_lossy().to_string();
            arquivos.push((nome, p));
        }
    }
    arquivos.sort_by(|a, b| a.0.cmp(&b.0));
    let mut mapa = BTreeMap::new();
    for (nome, _) in &arquivos {
        mapa.insert(nome.clone(), ());
    }
    let mut codigo = String::from("pub static MODULOS_EMBUTIDOS: &[(&str, &str)] = &[\n");
    for (nome, caminho) in &arquivos {
        codigo.push_str(&format!("    ({nome:?}, include_str!({:?})),\n", caminho.to_string_lossy()));
    }
    codigo.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("modulos.rs");
    std::fs::write(&out, codigo).expect("escrever modulos.rs");
    println!("cargo:rerun-if-changed={}", stdlib.display());
}
