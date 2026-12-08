//! Copia os módulos Nebula de `stdlib/` para o diretório do perfil
//! (`target/<perfil>/stdlib`), ao lado do `neb.exe` — é onde
//! `locate_module` procura a biblioteca padrão instalada.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let src_dir = manifest.join("stdlib");
    println!("cargo:rerun-if-changed={}", src_dir.display());
    let Ok(out_dir) = std::env::var("OUT_DIR") else { return };
    // OUT_DIR fica sob target/<perfil>/build/... — sobe até o diretório do perfil.
    let mut profile_dir: Option<PathBuf> = None;
    for anc in PathBuf::from(&out_dir).ancestors() {
        if matches!(anc.file_name().and_then(|s| s.to_str()), Some("debug") | Some("release")) {
            profile_dir = Some(anc.to_path_buf());
            break;
        }
    }
    let Some(profile_dir) = profile_dir else { return };
    let dst_dir = profile_dir.join("stdlib");
    let Ok(entries) = std::fs::read_dir(&src_dir) else { return };
    if std::fs::create_dir_all(&dst_dir).is_err() { return; }
    for entry in entries.flatten() {
        let path = entry.path();
        let is_module = matches!(path.extension().and_then(|s| s.to_str()), Some("neb") | Some("modneb"));
        if path.is_file() && is_module {
            if let Some(name) = path.file_name() {
                let _ = std::fs::copy(&path, dst_dir.join(name));
            }
        }
    }
}
