//! Servidor LSP (`neb lsp`) — Stage 9.4: transporte Content-Length,
//! lifecycle, documentos, diagnósticos ao vivo.
//!
//! stdout carrega **somente** mensagens do protocolo. Logs vão para
//! stderr. Exceções por requisição viram erro JSON-RPC, nunca crash.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};

use serde_json::{json, Map, Value};

use crate::{analyze_text, Overlay};

const SERVER_NAME: &str = "nebula-lsp";

fn log(msg: &str) {
    eprintln!("[{}] {}", SERVER_NAME, msg);
}

pub struct Server {
    documents: HashMap<String, String>,
    pub initialized: bool,
    pub shutdown_requested: bool,
    pub exit_code: i32,
    /// Última análise boa por uri (fallback enquanto há erro de sintaxe).
    last_good: HashMap<String, String>,
}

impl Server {
    pub fn new() -> Self {
        Server {
            documents: HashMap::new(),
            initialized: false,
            shutdown_requested: false,
            exit_code: 1,
            last_good: HashMap::new(),
        }
    }

    fn overlay(&self) -> Overlay {
        let mut ov = Overlay::new();
        for (uri, text) in &self.documents {
            if let Some(path) = uri_to_path(uri) {
                ov.set(&path, text.clone());
            }
        }
        ov
    }

    fn publish_diagnostics(&self, uri: &str, out: &mut dyn FnMut(String)) {
        let Some(text) = self.documents.get(uri) else { return };
        let path = uri_to_path(uri).unwrap_or_else(|| uri.to_string());
        let overlay = self.overlay();
        let analysis = analyze_text(&path, text, &overlay);
        let lines: Vec<&str> = text.split('\n').collect();
        let mut diags = Vec::new();
        for d in &analysis.diagnostics {
            let start = lsp_pos(&lines, d.line, d.col);
            let mut end = lsp_pos(&lines, d.end_line, d.end_col);
            if (end.0, end.1) <= (start.0, start.1) {
                end = (start.0, start.1 + 1);
            }
            diags.push(json!({
                "range": {
                    "start": {"line": start.0, "character": start.1},
                    "end": {"line": end.0, "character": end.1}
                },
                "severity": d.severity.lsp(),
                "code": if d.code.is_empty() { Value::Null } else { json!(d.code) },
                "source": "nebula-lint",
                "message": d.message,
            }));
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {"uri": uri, "diagnostics": diags}
        });
        out(frame(&msg));
    }

    pub fn handle(&mut self, req: &Value, out: &mut dyn FnMut(String)) {
        let obj = match req.as_object() {
            Some(o) => o.clone(),
            None => return,
        };
        let method = obj.get("method").and_then(|m| m.as_str()).unwrap_or("").to_string();
        let id = obj.get("id").cloned();
        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        // Requisições antes de initialize (exceto initialize/exit) -> erro -32002
        if !self.initialized && id.is_some() && method != "initialize" && method != "exit" {
            send_error(out, &id, -32002, "Servidor ainda não inicializado");
            return;
        }

        match method.as_str() {
            "initialize" => {
                self.initialized = true;
                let result = json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "diagnosticProvider": {"identifier": "nebula", "interFileDependencies": true, "workspaceDiagnostics": false}
                    },
                    "serverInfo": {"name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION")},
                });
                send_result(out, &id, result);
            }
            "initialized" => {}
            "shutdown" => {
                self.shutdown_requested = true;
                self.exit_code = 0;
                send_result(out, &id, Value::Null);
            }
            "exit" => {
                std::process::exit(if self.shutdown_requested { 0 } else { 1 });
            }
            "$/cancelRequest" => {}
            "textDocument/didOpen" => {
                if let Some(td) = params.get("textDocument") {
                    let uri = td.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let text = td.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    self.documents.insert(uri.clone(), text);
                    self.publish_diagnostics(&uri, out);
                }
            }
            "textDocument/didChange" => {
                if let Some(td) = params.get("textDocument") {
                    let uri = td.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if let Some(changes) = params.get("contentChanges").and_then(|v| v.as_array()) {
                        if let Some(last) = changes.last() {
                            let text = last.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            self.documents.insert(uri.clone(), text);
                            self.publish_diagnostics(&uri, out);
                        }
                    }
                }
            }
            "textDocument/didClose" => {
                if let Some(td) = params.get("textDocument") {
                    let uri = td.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    self.documents.remove(&uri);
                    let msg = json!({
                        "jsonrpc": "2.0",
                        "method": "textDocument/publishDiagnostics",
                        "params": {"uri": uri, "diagnostics": []}
                    });
                    out(frame(&msg));
                }
            }
            "textDocument/didSave" => {
                if let Some(td) = params.get("textDocument") {
                    let uri = td.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if let Some(text) = params.get("text").and_then(|v| v.as_str()) {
                        self.documents.insert(uri.clone(), text.to_string());
                    }
                    self.publish_diagnostics(&uri, out);
                }
            }
            "workspace/didChangeConfiguration" | "workspace/didChangeWatchedFiles" => {}
            _ => {
                if id.is_some() {
                    // Recursos completos chegam em 9.5; por ora -32601.
                    send_error(out, &id, -32601, &format!("Método não encontrado: {}", method));
                }
            }
        }
        let _ = &self.last_good;
    }
}

fn send_result(out: &mut dyn FnMut(String), id: &Option<Value>, result: Value) {
    let Some(id) = id else { return };
    let msg = json!({"jsonrpc": "2.0", "id": id, "result": result});
    out(frame(&msg));
}

fn send_error(out: &mut dyn FnMut(String), id: &Option<Value>, code: i64, message: &str) {
    let Some(id) = id else { return };
    let msg = json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}});
    out(frame(&msg));
}

pub fn frame(msg: &Value) -> String {
    let body = msg.to_string();
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
}

/// uri file:// -> caminho local (Windows: /C:/ -> C:\).
pub fn uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = percent_decode(rest);
    // /C:/x ou rede //host/share
    let mut p = decoded.as_str();
    if p.starts_with('/') && p.len() > 2 && p.as_bytes()[2] == b':' {
        p = &p[1..];
    }
    Some(p.replace('/', "\\"))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// (linha, col) 1-based code points -> (linha, UTF-16) 0-based.
pub fn lsp_pos(lines: &[&str], line_1based: usize, col_1based: usize) -> (usize, usize) {
    let line0 = line_1based.saturating_sub(1).min(lines.len().saturating_sub(1));
    let text = lines.get(line0).copied().unwrap_or("").trim_end_matches('\r');
    let col_cp = col_1based.saturating_sub(1);
    let units: usize = text.chars().take(col_cp).map(|c| if (c as u32) > 0xFFFF { 2 } else { 1 }).sum();
    (line0, units)
}

/// Inverso: (linha, UTF-16) 0-based -> (linha, col) 1-based code points.
pub fn cp_pos(lines: &[&str], line0: usize, utf16_col: usize) -> (usize, usize) {
    let text = lines.get(line0).copied().unwrap_or("").trim_end_matches('\r');
    let mut units = 0usize;
    let mut cp = 0usize;
    for ch in text.chars() {
        if units >= utf16_col { break; }
        units += if (ch as u32) > 0xFFFF { 2 } else { 1 };
        cp += 1;
    }
    (line0 + 1, cp + 1)
}

/// Loop principal do servidor sobre stdin/stdout travados.
pub fn serve() {
    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let mut server = Server::new();
    let mut stdout = std::io::stdout().lock();
    log("iniciando (neb lsp)");

    let mut writer = |msg: String, stdout: &mut dyn Write| {
        let _ = stdout.write_all(msg.as_bytes());
        let _ = stdout.flush();
    };

    loop {
        let headers = match read_headers(&mut reader) {
            Some(h) => h,
            None => break,
        };
        let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
        if len == 0 { continue; }
        let mut body = vec![0u8; len];
        if reader.read_exact(&mut body).is_err() { break; }
        let text = String::from_utf8_lossy(&body).to_string();
        let req: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                log(&format!("json inválido: {}", e));
                let msg = json!({"jsonrpc": "2.0", "id": Value::Null, "error": {"code": -32700, "message": "Erro de parse JSON"}});
                writer(frame(&msg), &mut stdout);
                continue;
            }
        };
        let mut out_msgs: Vec<String> = Vec::new();
        {
            let mut sink = |m: String| out_msgs.push(m);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                server.handle(&req, &mut sink);
            }));
            if let Err(_) = result {
                log("exceção ao processar requisição (recuperado)");
                let id = req.get("id").cloned().unwrap_or(Value::Null);
                let msg = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": "Erro interno"}});
                out_msgs.push(frame(&msg));
            }
        }
        for m in out_msgs {
            writer(m, &mut stdout);
        }
        if server.shutdown_requested && req.get("method").and_then(|v| v.as_str()) == Some("exit") {
            break;
        }
    }
    log(&format!("encerrando com código {}", server.exit_code));
}

fn read_headers(reader: &mut impl BufRead) -> Option<HashMap<String, String>> {
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(_) => return None,
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if headers.is_empty() { continue; }
            return Some(headers);
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_positions() {
        // emoji = 2 UTF-16 units, 1 code point
        let lines = ["falar(\"a😀b\")"];
        // f(0)a(1)l(2)a(3)r(4)((5)"(6)a(7)😀(8-9)b(10): cp 8 (😀) -> utf16 8; cp 9 (b) -> utf16 10
        assert_eq!(lsp_pos(&lines, 1, 10), (0, 10));
        assert_eq!(cp_pos(&lines, 0, 10), (1, 10));
    }

    #[test]
    fn uri_windows() {
        assert_eq!(uri_to_path("file:///C:/projetos/x.neb").as_deref(), Some(r"C:\projetos\x.neb"));
        assert_eq!(uri_to_path("file:///home/u/x.neb").as_deref(), Some(r"\home\u\x.neb"));
    }

    #[test]
    fn initialize_e_diagnostics() {
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        server.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}), &mut |m| out.push(m));
        assert!(out[0].contains("\"result\""));
        let mut out2: Vec<String> = Vec::new();
        server.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": "file:///C:/t.nex.neb", "text": "falar(x)\n"}}}), &mut |m| out2.push(m));
        assert!(out2.iter().any(|m| m.contains("publishDiagnostics")), "{:?}", out2);
        assert!(out2.iter().any(|m| m.contains("NEB101")), "{:?}", out2);
    }

    #[test]
    fn unknown_before_initialize() {
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        server.handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "textDocument/hover", "params": {}}), &mut |m| out.push(m));
        assert!(out[0].contains("-32002"), "{}", out[0]);
    }
}
