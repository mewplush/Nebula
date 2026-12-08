use std::path::{Path, PathBuf};
use crate::model::LintConfig;

/// Procura `.neblint` da pasta do arquivo para cima.
/// Linhas: `ignore=NEB202,NEB204` e `dicas=sim`.
pub fn load_for(file: &str) -> LintConfig {
    let mut cfg = LintConfig::default();
    let mut dir: Option<PathBuf> = Path::new(file).parent().map(|p| p.to_path_buf());
    if dir.as_ref().map(|d| d.as_os_str().is_empty()).unwrap_or(true) {
        dir = Some(PathBuf::from("."));
    }
    let mut cur = dir;
    for _ in 0..64 {
        let Some(d) = cur.clone() else { break };
        let cand = d.join(".neblint");
        if cand.exists() {
            if let Ok(text) = std::fs::read_to_string(&cand) {
                cfg.path = Some(cand.to_string_lossy().to_string());
                for line in text.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') { continue; }
                    if let Some(rest) = line.strip_prefix("ignore=") {
                        for code in rest.split(',') {
                            let code = code.trim().to_string();
                            if !code.is_empty() { cfg.ignore.push(code); }
                        }
                    } else if line == "dicas=sim" {
                        cfg.dicas = true;
                    } else if line == "dicas=nao" || line == "dicas=não" {
                        cfg.dicas = false;
                    }
                }
                return cfg;
            }
        }
        let parent = d.parent().map(|p| p.to_path_buf());
        if parent.as_ref() == Some(&d) { break; }
        cur = parent;
    }
    cfg
}
