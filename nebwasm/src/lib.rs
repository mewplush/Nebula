//! Runner Nebula para WebAssembly.
//!
//! Expõe `executar(codigo, entrada)` e `diagnosticar(codigo)` como JSON:
//! - executar → {"stdout": "...", "stderr": "...", "erro": null|"msg", "exit": null|int}
//! - diagnosticar → JSON de `rustneb::check_diagnostics_json` (ou {"erro": "msg"})

use std::collections::HashMap;

mod modulos_embutidos {
    include!(concat!(env!("OUT_DIR"), "/modulos.rs"));
}

fn bundle() -> HashMap<String, String> {
    modulos_embutidos::MODULOS_EMBUTIDOS
        .iter()
        .map(|(nome, fonte)| (nome.to_string(), fonte.to_string()))
        .collect()
}

fn escapar_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn json_texto(s: &str) -> String {
    format!("\"{}\"", escapar_json(s))
}

#[wasm_bindgen::prelude::wasm_bindgen]
pub fn executar(codigo: &str, entrada: &str) -> String {
    nebrt::builtins::wasm_definir_entrada(entrada.as_bytes());
    nebrt::builtins::wasm_limpar();
    let resultado = rustneb::run_bundled("app.neb", codigo, bundle());
    let saida = nebrt::builtins::wasm_tomar_saida();
    let stderr = nebrt::builtins::wasm_tomar_erro();
    let exit = nebrt::builtins::wasm_tomar_exit();
    match resultado {
        Ok(()) => format!(
            "{{\"stdout\":{},\"stderr\":{},\"erro\":null,\"exit\":{}}}",
            json_texto(&saida),
            json_texto(&stderr),
            exit.map(|c| c.to_string()).unwrap_or_else(|| "null".to_string())
        ),
        Err(e) => match exit {
            Some(code) => format!(
                "{{\"stdout\":{},\"stderr\":{},\"erro\":null,\"exit\":{}}}",
                json_texto(&saida),
                json_texto(&stderr),
                code
            ),
            None => format!(
                "{{\"stdout\":{},\"stderr\":{},\"erro\":{},\"exit\":null}}",
                json_texto(&saida),
                json_texto(&stderr),
                json_texto(&e)
            ),
        },
    }
}

#[wasm_bindgen::prelude::wasm_bindgen]
pub fn formatar(codigo: &str) -> String {
    match rustneb::format_source("app.neb", codigo) {
        Ok(s) => format!("{{\"formatado\":{}}}", json_texto(&s)),
        Err(e) => format!("{{\"erro\":{}}}", json_texto(&e)),
    }
}

#[wasm_bindgen::prelude::wasm_bindgen]
pub fn diagnosticar(codigo: &str) -> String {
    match rustneb::check_diagnostics("app.neb", codigo) {
        Ok(diags) => rustneb::check_diagnostics_json(&diags),
        Err(e) => format!("{{\"erro\":{}}}", json_texto(&e)),
    }
}
