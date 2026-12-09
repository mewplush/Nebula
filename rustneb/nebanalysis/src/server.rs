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

/// Log de requisições (método + id, ida e volta) — ligado com
/// `NEB_LSP_LOG=1` no ambiente do servidor. Sem a variável, o servidor
/// só loga o ciclo de vida (início/fim, JSON inválido, panic recuperado),
/// que é o que aparece no canal "Nebula LSP" do VS Code por padrão.
fn log_requests() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("NEB_LSP_LOG").map(|v| v != "0").unwrap_or(false))
}

pub struct Server {
    documents: HashMap<String, String>,
    analyses: HashMap<String, crate::Analysis>,
    pub initialized: bool,
    pub shutdown_requested: bool,
    pub exit_code: i32,
    /// Última análise boa por uri (fallback enquanto há erro de sintaxe).
    last_good: HashMap<String, (String, crate::Analysis)>,
}

impl Server {
    pub fn new() -> Self {
        Server {
            documents: HashMap::new(),
            analyses: HashMap::new(),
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

    fn publish_diagnostics(&mut self, uri: &str, out: &mut dyn FnMut(String)) {
        let Some(text) = self.documents.get(uri).cloned() else { return };
        let path = uri_to_path(uri).unwrap_or_else(|| uri.to_string());
        let overlay = self.overlay();
        let analysis = analyze_text(&path, &text, &overlay);
        let has_syntax_error = analysis.diagnostics.iter().any(|d| d.code == "NEB001");
        if !has_syntax_error {
            self.last_good.insert(uri.to_string(), (text.clone(), analysis.clone()));
        }
        self.analyses.insert(uri.to_string(), analysis);
        let lines: Vec<&str> = text.split('\n').collect();
        let mut diags = Vec::new();
        let analysis = self.analyses.get(uri).unwrap();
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
        if self.shutdown_requested && id.is_some() && method != "exit" {
            send_error(out, &id, -32600, "Servidor em desligamento");
            return;
        }

        match method.as_str() {
            "initialize" => {
                self.initialized = true;
                let result = json!({
                    "capabilities": {
                        "textDocumentSync": {"openClose": true, "change": 1, "save": {"includeText": false}},
                        "documentSymbolProvider": true,
                        "hoverProvider": true,
                        "definitionProvider": true,
                        "completionProvider": {"triggerCharacters": [".", "(", ","], "resolveProvider": false},
                        "codeActionProvider": {"codeActionKinds": ["quickfix", "source.organizeImports"]},
                        "referencesProvider": true,
                        "renameProvider": {"prepareProvider": true},
                        "signatureHelpProvider": {"triggerCharacters": ["(", ","], "retriggerCharacters": []},
                        "documentFormattingProvider": true,
                        "documentHighlightProvider": true,
                        "foldingRangeProvider": true,
                        "workspaceSymbolProvider": true,
                        "semanticTokensProvider": {"legend": {"tokenTypes": ["function", "method", "class", "variable", "parameter", "type", "keyword", "string", "number"], "tokenModifiers": []}, "range": false, "full": true},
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
            "textDocument/documentSymbol" => {
                let result = self.on_document_symbol(&params);
                send_result(out, &id, result);
            }
            "textDocument/hover" => {
                let result = self.on_hover(&params);
                send_result(out, &id, result);
            }
            "textDocument/definition" => {
                let result = self.on_definition(&params);
                send_result(out, &id, result);
            }
            "textDocument/completion" => {
                let result = self.on_completion(&params);
                send_result(out, &id, result);
            }
            "textDocument/codeAction" => {
                let result = self.on_code_action(&params);
                send_result(out, &id, result);
            }
            "textDocument/references" => {
                let result = self.on_references(&params);
                send_result(out, &id, result);
            }
            "textDocument/prepareRename" => {
                let result = self.on_prepare_rename(&params);
                send_result(out, &id, result);
            }
            "textDocument/rename" => {
                let result = self.on_rename(&params);
                send_result(out, &id, result);
            }
            "textDocument/signatureHelp" => {
                let result = self.on_signature_help(&params);
                send_result(out, &id, result);
            }
            "textDocument/formatting" => {
                let result = self.on_formatting(&params);
                send_result(out, &id, result);
            }
            "textDocument/semanticTokens/full" => {
                let result = self.on_semantic_tokens(&params);
                send_result(out, &id, result);
            }
            "textDocument/documentHighlight" => {
                let result = self.on_document_highlight(&params);
                send_result(out, &id, result);
            }
            "textDocument/foldingRange" => {
                let result = self.on_folding_range(&params);
                send_result(out, &id, result);
            }
            "workspace/symbol" => {
                let result = self.on_workspace_symbol(&params);
                send_result(out, &id, result);
            }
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


// ------------------------------------------------------------------
// Recursos (Stage 9.5): outline, hover, definição, completar, ações.
// ------------------------------------------------------------------

fn param_default_suffix(sym: &crate::model::Symbol, i: usize) -> String {
    match sym.param_defaults.get(i).and_then(|d| d.as_ref()) {
        Some(txt) => format!(" = {}", txt),
        None if sym.has_defaults.get(i).copied().unwrap_or(false) => " = …".to_string(),
        None => String::new(),
    }
}

fn describe_symbol(sym: &crate::model::Symbol) -> String {
    let base = describe_symbol_base(sym);
    match &sym.doc {
        Some(d) if !d.trim().is_empty() => format!("{}\n\n{}", base, d.trim()),
        _ => base,
    }
}

fn describe_symbol_base(sym: &crate::model::Symbol) -> String {
    use crate::model::SymbolKind;
    match sym.kind {
        SymbolKind::Function | SymbolKind::Method => {
            let prefix = if sym.kind == SymbolKind::Method { "método" } else { "função" };
            let mut params: Vec<String> = sym.params.iter().enumerate().map(|(i, p)| {
                let mut t = p.clone();
                if let Some(Some(ty)) = sym.param_types.get(i) {
                    if let Some(elem) = ty.strip_prefix("...") {
                        t = format!("...{}", t);
                        t += &format!(": {}", elem);
                    } else {
                        t += &format!(": {}", ty);
                    }
                }
                t += &param_default_suffix(sym, i);
                t
            }).collect();
            if sym.kind == SymbolKind::Method && !params.is_empty() && params[0] == "esse" {
                params.remove(0);
            }
            let ret = sym.return_type.as_ref().map(|r| format!(" -> {}", r)).unwrap_or_default();
            format!("```nebula\n{} {}({}){}\n```", prefix, sym.name, params.join(", "), ret)
        }
        SymbolKind::Class => {
            let mut head = format!("classe {}", sym.name);
            let mut body = String::new();
            if let Some(ci) = &sym.class_info {
                if let Some(parent) = &ci.parent { head += &format!(" extende {}", parent); }
                if let Some(ctor) = ci.methods.get("construtor").or_else(|| ci.methods.get("principal")) {
                    body += &format!("\n\nConstrutor: `construtor{}`", signature_of(ctor));
                }
                if !ci.methods.is_empty() {
                    let mut names: Vec<String> = ci.methods.keys().cloned().collect();
                    names.sort();
                    body += &format!("\n\nMétodos: {}", names.iter().map(|n| format!("`{}`", n)).collect::<Vec<_>>().join(", "));
                }
                if !ci.attributes.is_empty() {
                    let mut attrs = ci.attributes.clone();
                    attrs.sort();
                    body += &format!("\n\nAtributos: {}", attrs.iter().map(|n| format!("`{}`", n)).collect::<Vec<_>>().join(", "));
                }
            }
            format!("```nebula\n{}\n```{}", head, body)
        }
        SymbolKind::ModuleScope | SymbolKind::Import => {
            format!("```nebula\nmódulo {}\n```", sym.name)
        }
        _ => {
            let declared = sym.annotation.clone().or_else(|| sym.ty.clone());
            let kind = match sym.kind {
                SymbolKind::Parameter => "parâmetro",
                SymbolKind::Constant => "declarar constante",
                SymbolKind::Field => "declarar",
                _ => "declarar",
            };
            let mut out = format!("```nebula\n{} {}", kind, sym.name);
            if let Some(t) = declared { out += &format!(": {}", t); }
            out += "\n```";
            out
        }
    }
}

fn symbol_lsp_kind(kind: &crate::model::SymbolKind) -> u32 {
    use crate::model::SymbolKind;
    match kind {
        SymbolKind::Class | SymbolKind::Enum => 5,
        SymbolKind::Method => 6,
        SymbolKind::Function => 12,
        SymbolKind::Variable | SymbolKind::Parameter => 13,
        SymbolKind::Constant => 14,
        SymbolKind::Field => 8,
        SymbolKind::ModuleScope | SymbolKind::Import => 9,
    }
}

fn completion_kind(kind: &crate::model::SymbolKind) -> u32 {
    use crate::model::SymbolKind;
    match kind {
        SymbolKind::Method => 2,
        SymbolKind::Function => 3,
        SymbolKind::Field => 5,
        SymbolKind::Variable | SymbolKind::Parameter => 6,
        SymbolKind::Class | SymbolKind::Enum => 7,
        SymbolKind::ModuleScope | SymbolKind::Import => 9,
        SymbolKind::Constant => 21,
    }
}

fn signature_of(sym: &crate::model::Symbol) -> String {
    let mut params: Vec<String> = sym.params.iter().enumerate().map(|(i, p)| {
        let mut t = p.clone();
        if let Some(Some(ty)) = sym.param_types.get(i) {
            if let Some(elem) = ty.strip_prefix("...") {
                t = format!("...{}", t);
                t += &format!(": {}", elem);
            } else {
                t += &format!(": {}", ty);
            }
        }
        t += &param_default_suffix(sym, i);
        t
    }).collect();
    if sym.kind == crate::model::SymbolKind::Method && !params.is_empty() && params[0] == "esse" {
        params.remove(0);
    }
    let ret = sym.return_type.as_ref().map(|r| format!(" -> {}", r)).unwrap_or_default();
    format!("({}){}", params.join(", "), ret)
}

const SNIPPETS: &[(&str, &str, &str)] = &[
    ("se … fim", "se", "se ${1:condição} então\n\t$0\nfim"),
    ("se … senão … fim", "se", "se ${1:condição} então\n\t$2\nsenão\n\t$0\nfim"),
    ("enquanto … fim", "enquanto", "enquanto ${1:condição} faça\n\t$0\nfim"),
    ("para cada … em … fim", "para", "para cada ${1:item} em ${2:itens} faça\n\t$0\nfim"),
    ("caminhando … de … até … fim", "caminhando", "caminhando ${1:i} de ${2:0} até ${3:10} faça\n\t$0\nfim"),
    ("função … fim", "função", "função ${1:nome} usando (${2})\n\t$0\nfim"),
    ("função … => …", "função", "função ${1:nome} usando (${2}) => ${0:valor}"),
    ("classe … fim", "classe", "classe ${1:Nome}\n\tconstrutor(esse${2})\n\t\t$0\n\tfim\nfim"),
    ("tentar … capturar … fim", "tentar", "tentar\n\t$1\ncapturar ${2:erro}\n\t$0\nfim"),
    ("de … importar …", "de", "de ${1:módulo} importar ${2:nome}"),
];

const KEYWORDS: &[&str] = &[
    "declarar", "constante", "se", "então", "entao", "senão", "senao", "fim", "enquanto", "faça", "faca",
    "para", "cada", "em", "função", "funcao", "estático", "estatico", "construtor", "retornar", "classe", "extende", "enum",
    "verdadeiro", "falso", "nulo", "não", "nao", "e", "ou", "importar", "de", "como", "usando",
    "tentar", "capturar", "caso", "comparar", "outro", "para", "caminhando", "até", "ate", "mudando",
    "conferir", "levantar", "detalhes", "continuar", "parar", "quebrar", "super", "esse", "igual", "mas",
];

const BUILTIN_NAMES_LSP: &[&str] = &[
    "falar", "tipo", "tamanho", "len", "inteiro", "texto", "str", "mostrar", "entrada", "entrada_bytes", "faixa",
    "ler_arquivo", "escrever_arquivo", "arquivo_existe", "listar_diretorio",
    "ler_bytes", "escrever_bytes", "escrever_erro",
    "argumentos", "variavel_ambiente", "ambiente", "diretorio_atual", "sair",
    "dividir", "picotar", "juntar", "limpar", "substituir", "começa_com", "comeca_com",
    "termina_com", "encontrar", "subtexto", "codigo_char", "ord", "caractere", "chr",
    "maiusculo", "minusculo", "formatar",
    "numero", "real", "piso", "teto", "arredondar", "absoluto", "raiz_quadrada", "raiz",
    "seno", "cosseno", "tangente", "arco_seno", "arco_cosseno", "arco_tangente", "logaritmo", "log10", "exponencial",
    "anexar_arquivo", "remover_arquivo", "renomear_arquivo", "criar_diretorio", "remover_diretorio",
    "eh_diretorio", "eh_arquivo", "tamanho_arquivo", "data_modificacao", "definir_variavel_ambiente",
    "sistema_operacional", "arquitetura", "agora_millis", "monotonico_millis", "esperar_millis",
    "executar_processo", "comando_existe", "bytes_aleatorios", "escrever",
    "regex_compilar", "regex_testar", "regex_buscar", "regex_buscar_todas", "regex_substituir",
    "comprimir_bytes", "descomprimir_bytes", "real_bits_bytes", "real_de_bits", "janela_criar", "janela_membro", "janela_criar", "janela_membro",
    "bit_e", "bit_ou", "bit_ou_exclusivo", "deslocar_esquerda", "deslocar_direita",
    "ordenar", "fatiar", "estourar", "pop", "inserir", "remover", "inverter", "contem",
    "chaves", "valores", "apagar",
];

const LIST_MEMBERS: &[&str] = &[
    "tamanho", "colocar", "adicionar", "empurrar", "ordenar", "inverter", "fatiar",
    "estourar", "pop", "inserir", "remover", "procurar", "contem", "juntar", "mapear", "filtrar",
];
const STRING_MEMBERS: &[&str] = &[
    "tamanho", "maiusculo", "minusculo", "limpar", "dividir", "picotar", "substituir",
    "começa_com", "comeca_com", "termina_com", "encontrar", "subtexto", "fatiar", "repetir",
];
const DICT_MEMBERS: &[&str] = &["tamanho", "chaves", "valores", "tem", "apagar", "remover", "limpar"];

fn lexical_state(prefix: &str) -> &'static str {
    // 'code' | 'string' | 'comment' (entende ${...} em strings)
    let chars: Vec<char> = prefix.chars().collect();
    let mut stack: Vec<char> = Vec::new(); // 's' string, 'e' expr
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let top = stack.last().copied();
        match top {
            Some('s') => {
                if ch == '\\' { i += 2; continue; }
                if ch == '"' { stack.pop(); }
                else if ch == '$' && i + 1 < chars.len() && chars[i + 1] == '{' {
                    stack.push('e');
                    i += 1;
                }
            }
            _ => {
                if ch == '"' { stack.push('s'); }
                else if ch == '#' && top.is_none() { return "comment"; }
                else if ch == '}' && top == Some('e') { stack.pop(); }
            }
        }
        i += 1;
    }
    if stack.last() == Some(&'s') { "string" } else { "code" }
}

fn is_ident_start(c: char) -> bool { c.is_alphanumeric() || c == '_' }
fn is_ident(c: char) -> bool { c.is_alphanumeric() || c == '_' }

fn word_before(text: &str, cp_col: usize) -> (String, usize) {
    // palavra contendo cp_col (code points, 0-based): expande p/ trás e p/ frente
    let chars: Vec<char> = text.chars().collect();
    let at = cp_col.min(chars.len());
    let mut start = at;
    while start > 0 && is_ident(chars[start - 1]) { start -= 1; }
    let mut end = at;
    while end < chars.len() && is_ident(chars[end]) { end += 1; }
    // se o cursor está logo após a palavra (fim), end==at e start<at: cobre.
    // se está logo antes (início), start==at<end: cobre também.
    if start == end { return (String::new(), start); }
    (chars[start..end].iter().collect(), start)
}

impl Server {
    fn doc_and_lines(&self, uri: &str) -> (String, Vec<String>) {
        let text = self.documents.get(uri).cloned().unwrap_or_default();
        let lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
        (text, lines)
    }

    fn position_in(&self, uri: &str, params: &Value) -> (usize, usize, Vec<String>) {
        let (_text, lines) = self.doc_and_lines(uri);
        let pos = params.get("position");
        let line0 = pos.and_then(|p| p.get("line")).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let ch = pos.and_then(|p| p.get("character")).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let raw: Vec<&str> = self.documents.get(uri).map(|t| t.split('\n').collect()).unwrap_or_default();
        let (_l, col) = cp_pos(&raw, line0.min(raw.len().saturating_sub(1)), ch);
        (line0, col.saturating_sub(1), lines)
    }

    fn analysis_usable(&self, uri: &str, line0: usize) -> Option<(String, crate::Analysis)> {
        if let Some(a) = self.analyses.get(uri) {
            let has_err = a.diagnostics.iter().any(|d| d.code == "NEB001");
            if !has_err {
                return Some((self.documents.get(uri).cloned().unwrap_or_default(), a.clone()));
            }
        }
        if let Some((text, analysis)) = self.last_good.get(uri) {
            let cur = self.documents.get(uri).cloned().unwrap_or_default();
            let cur_lines: Vec<&str> = cur.split('\n').collect();
            let good_lines: Vec<&str> = text.split('\n').collect();
            if line0 < cur_lines.len() && line0 < good_lines.len() && cur_lines[line0] == good_lines[line0] {
                return Some((text.clone(), analysis.clone()));
            }
        }
        // Com erro de sintaxe e sem last-good para a linha: tenta reparar
        // (trunca no fim da linha do cursor + sufixos) para o hover ainda
        // resolver símbolos definidos antes do erro.
        {
            let cur = self.documents.get(uri).cloned().unwrap_or_default();
            let cur_lines: Vec<&str> = cur.split('\n').collect();
            if line0 < cur_lines.len() {
                let path = uri_to_path(uri).unwrap_or_else(|| uri.to_string());
                let overlay = self.overlay();
                let col = cur_lines[line0].chars().count();
                if let Some(r) = Self::try_repair(&path, &cur, &overlay, line0, col) {
                    return Some(r);
                }
            }
        }
        self.analyses.get(uri).map(|a| (self.documents.get(uri).cloned().unwrap_or_default(), a.clone()))
    }

    fn on_document_symbol(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some((text, analysis)) = self.analysis_usable(&uri, 0) else { return json!([]) };
        let lines: Vec<&str> = text.split('\n').collect();
        // aninha por profundidade (outline é plano com depth)
        fn build(entries: &[crate::model::OutlineEntry], lines: &[&str], idx: &mut usize, depth: usize) -> Vec<Value> {
            let mut out = Vec::new();
            while *idx < entries.len() {
                let e = &entries[*idx];
                if e.depth < depth { break; }
                if e.depth > depth {
                    // filho sem pai correspondente: trata no nível atual
                }
                *idx += 1;
                let children = build(entries, lines, idx, e.depth + 1);
                let start = lsp_pos(lines, e.line, e.col);
                let end = (start.0, start.1 + e.name.chars().count());
                out.push(json!({
                    "name": e.name,
                    "kind": symbol_lsp_kind(&e.kind),
                    "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}},
                    "selectionRange": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}},
                    "children": children,
                }));
            }
            out
        }
        let mut idx = 0;
        json!(build(&analysis.outline, &lines, &mut idx, 0))
    }

    fn on_hover(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (line0, col_cp, lines) = self.position_in(&uri, params);
        let Some((text, analysis)) = self.analysis_usable(&uri, line0) else { return Value::Null };
        let (word, wstart) = {
            let line_text = lines.get(line0).cloned().unwrap_or_default();
            word_before(&line_text, col_cp)
        };
        if word.is_empty() { return Value::Null; }
        let raw_lines: Vec<&str> = text.split('\n').collect();
        // Membro de instância (`ana.depositar`, `ana.saldo`): resolve pela
        // cadeia antes do ponto, seguindo o tipo da variável — inclusive
        // classes importadas, que não estão em `definitions` locais.
        {
            let line_text = lines.get(line0).cloned().unwrap_or_default();
            let chars: Vec<char> = line_text.chars().collect();
            let mut p = wstart.min(chars.len());
            while p > 0 && chars[p - 1] == ' ' { p -= 1; }
            if p > 0 && chars[p - 1] == '.' {
                let mut s = p - 1;
                while s > 0 && (is_ident(chars[s - 1]) || chars[s - 1] == '.') { s -= 1; }
                let chain: String = chars[s..p - 1].iter().collect();
                let segs: Vec<String> = chain.split('.').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect();
                if !segs.is_empty() {
                    if let Some(md) = member_markdown(&analysis, line0, col_cp, &segs, &word) {
                        let start = lsp_pos(&raw_lines, line0 + 1, wstart + 1);
                        let end = (start.0, start.1 + len_utf16_of(&word));
                        return json!({
                            "contents": {"kind": "markdown", "value": md},
                            "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}}
                        });
                    }
                }
            }
        }
        // Nome de módulo (`importar X de texto`): mostra o módulo e seu caminho.
        if let Some(idx) = analysis.modules.get(&word) {
            let start = lsp_pos(&raw_lines, line0 + 1, wstart + 1);
            let end = (start.0, start.1 + len_utf16_of(&word));
            return json!({
                "contents": {"kind": "markdown", "value": format!("```nebula\nmódulo {}\n```\n{}", word, idx.path)},
                "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}}
            });
        }
        // símbolo definido local ou em módulo
        let mut found: Option<(crate::model::Symbol, Option<String>)> = None;
        for sym in &analysis.definitions {
            if sym.name == word { found = Some((sym.clone(), None)); break; }
        }
        if found.is_none() {
            for (modname, idx) in &analysis.modules {
                if let Some(sym) = idx.symbols.get(&word) {
                    let _ = modname;
                    found = Some((sym.clone(), Some(idx.path.clone())));
                    break;
                }
            }
        }
        // `importar Pessoa de bank`: hover sobre o nome deve mostrar a
        // classe do módulo, não o símbolo seco do import.
        if let Some((sym, _)) = &found {
            if sym.kind == crate::model::SymbolKind::Import {
                for idx in analysis.modules.values() {
                    if let Some(ms) = idx.symbols.get(&word) {
                        if matches!(ms.kind, crate::model::SymbolKind::Class | crate::model::SymbolKind::Enum | crate::model::SymbolKind::Function | crate::model::SymbolKind::Method) {
                            found = Some((ms.clone(), Some(idx.path.clone())));
                            break;
                        }
                    }
                }
            }
        }
        if let Some((sym, _file)) = found {
            // `Classe(` — nome de classe numa chamada de construtor mostra
            // o CONSTRUTOR (assinatura + doc dele), não a classe.
            let is_ctor_call = sym.kind == crate::model::SymbolKind::Class && {
                let lt = lines.get(line0).cloned().unwrap_or_default();
                let after: String = lt.chars().skip(wstart + word.chars().count()).collect();
                after.trim_start().starts_with('(')
            };
            if is_ctor_call {
                if let Some(ci) = &sym.class_info {
                    if let Some(ctor) = ci.methods.get("construtor").or_else(|| ci.methods.get("principal")) {
                        let start = lsp_pos(&raw_lines, line0 + 1, wstart + 1);
                        let end = (start.0, start.1 + len_utf16_of(&word));
                        return json!({
                            "contents": {"kind": "markdown", "value": describe_symbol(ctor)},
                            "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}}
                        });
                    }
                }
            }
            let start = lsp_pos(&raw_lines, line0 + 1, wstart + 1);
            let end = (start.0, start.1 + len_utf16_of(&word));
            return json!({
                "contents": {"kind": "markdown", "value": describe_symbol(&sym)},
                "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}}
            });
        }
        if BUILTIN_NAMES_LSP.contains(&word.as_str()) {
            if let Some(line_text) = lines.get(line0) {
                let chars: Vec<char> = line_text.chars().collect();
                let mut s = col_cp;
                while s > 0 && is_ident(chars[s - 1]) { s -= 1; }
                let mut e = col_cp;
                while e < chars.len() && is_ident(chars[e]) { e += 1; }
                let start = lsp_pos(&raw_lines, line0 + 1, s + 1);
                let end = lsp_pos(&raw_lines, line0 + 1, e + 1);
                // Assinatura/doc do registro único de specs (nebrt).
                let md = match nebrt::builtins::native_specs().iter().find(|sp| sp.name == word) {
                    Some(sp) => format!("```nebula\n{}\n```\n{}", sp.signature, sp.doc),
                    None => format!("```nebula\n{}\n```\nnome nativo da Nebula", word),
                };
                return json!({
                    "contents": {"kind": "markdown", "value": md},
                    "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}}
                });
            }
        }
        Value::Null
    }

    fn on_definition(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (line0, col_cp, lines) = self.position_in(&uri, params);
        let Some((text, analysis)) = self.analysis_usable(&uri, line0) else { return Value::Null };
        let word = lines.get(line0).map(|l| word_before(l, col_cp).0).unwrap_or_default();
        if word.is_empty() { return Value::Null; }
        let raw_lines: Vec<&str> = text.split('\n').collect();
        for sym in &analysis.definitions {
            if sym.name == word {
                let start = lsp_pos(&raw_lines, sym.line, sym.col);
                let end = (start.0, start.1 + word.chars().count());
                return json!({
                    "uri": uri,
                    "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}}
                });
            }
        }
        if let Some(idx) = analysis.modules.get(&word) {
            let other_text = self.text_of_file(&idx.path);
            let other_lines: Vec<&str> = other_text.split('\n').collect();
            let start = lsp_pos(&other_lines, 1, 1);
            let end = (start.0, start.1 + len_utf16_of(&word));
            return json!({
                "uri": path_to_uri(&idx.path),
                "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}}
            });
        }
        for (_modname, idx) in &analysis.modules {
            if let Some(sym) = idx.symbols.get(&word) {
                let other_text = self.text_of_file(&idx.path);
                let other_lines: Vec<&str> = other_text.split('\n').collect();
                let start = lsp_pos(&other_lines, sym.line, sym.col);
                let end = (start.0, start.1 + word.chars().count());
                let target_uri = path_to_uri(&idx.path);
                return json!({
                    "uri": target_uri,
                    "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}}
                });
            }
        }
        Value::Null
    }

    fn text_of_file(&self, path: &str) -> String {
        for (uri, text) in &self.documents {
            if let Some(p) = uri_to_path(uri) {
                if p.replace('\\', "/") == path.replace('\\', "/") { return text.clone(); }
            }
        }
        std::fs::read_to_string(path).unwrap_or_default()
    }

    /// Repara texto com erro de sintaxe na linha do cursor para fins de
    /// análise (completion/hover): tenta completar a linha truncada no
    /// cursor (`x`, `x então`) mantendo o resto do arquivo; se ainda não
    /// parsear, trunca o arquivo no cursor e fecha blocos com `fim`.
    /// Devolve o primeiro candidato sem NEB001.
    fn try_repair(path: &str, text: &str, overlay: &Overlay, line0: usize, col_cp: usize) -> Option<(String, crate::Analysis)> {
        let lines: Vec<&str> = text.split('\n').collect();
        if line0 >= lines.len() { return None; }
        let prefixo: String = lines[line0].chars().take(col_cp).collect();
        let mut candidates: Vec<String> = Vec::new();
        for suf in ["x", "x então"] {
            let mut ls: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
            ls[line0] = format!("{}{}", prefixo, suf);
            candidates.push(ls.join("\n"));
        }
        let mut head = String::new();
        for l in &lines[..line0] { head.push_str(l); head.push('\n'); }
        head.push_str(&prefixo);
        for suf in ["x", "x então", "x então\nfim", "x\nfim\nfim\nfim", "x então\nfim\nfim\nfim", "x()\nfim\nfim\nfim\nfim"] {
            candidates.push(format!("{}{}", head, suf));
        }
        for cand in candidates {
            let a = analyze_text(path, &cand, overlay);
            if !a.diagnostics.iter().any(|d| d.code == "NEB001") {
                return Some((cand, a));
            }
        }
        None
    }

    fn on_completion(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        if !self.documents.contains_key(&uri) { return Value::Null; }
        let (line0, col_cp, lines) = self.position_in(&uri, params);
        let line_text = lines.get(line0).cloned().unwrap_or_default();
        let path = uri_to_path(&uri).unwrap_or_else(|| uri.clone());
        // Análise p/ completar: atual; com erro, repara a linha truncando
        // no cursor + identificador dummy (completa `duracao.` →
        // `duracao.x`, sem apagar a definição da linha como antes).
        let overlay = self.overlay();
        let mut text = self.documents.get(&uri).cloned().unwrap_or_default();
        let mut analysis = analyze_text(&path, &text, &overlay);
        let has_err = analysis.diagnostics.iter().any(|d| d.code == "NEB001");
        if has_err {
            if let Some((repaired, a2)) = Self::try_repair(&path, &text, &overlay, line0, col_cp) {
                analysis = a2;
                text = repaired;
            }
        }
        // Módulos disponíveis (stdlib/disco/overlay) + índice sob demanda
        // do módulo digitado após `de` na linha (para oferecer os nomes).
        // Vale para as duas formas: `importar N de <mod>` (mod no fim) e
        // `de <mod> importar N` (mod é o primeiro token após `de`).
        let available = crate::available_modules(&overlay, &path);
        {
            let prefixo: String = line_text.chars().take(col_cp).collect();
            if let Some(de_pos) = find_word(&prefixo, "de") {
                let resto = prefixo[de_pos + 2..].trim_start();
                let mw = resto.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
                if !mw.is_empty() && !analysis.modules.contains_key(mw) {
                    if let Some(idx) = crate::module_index_for(&overlay, &path, mw) {
                        analysis.modules.insert(mw.to_string(), idx);
                    }
                }
            }
        }
        let items = complete_items(&analysis, &line_text, col_cp, line0 + 1, &path, &available);
        json!({"isIncomplete": false, "items": items})
    }

    fn on_code_action(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some(analysis) = self.analyses.get(&uri).cloned() else { return json!([]) };
        let Some(text) = self.documents.get(&uri).cloned() else { return json!([]) };
        let lines: Vec<&str> = text.split('\n').collect();
        let only: Vec<String> = params.get("context").and_then(|c| c.get("only")).and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        let wants = |kind: &str| only.is_empty() || only.iter().any(|o| kind == o || kind.starts_with(&format!("{}.", o)));
        let range_start = params.get("range").and_then(|r| r.get("start"));
        let req_line = range_start.and_then(|p| p.get("line")).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let req_char = range_start.and_then(|p| p.get("character")).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let (_rl, req_col_cp) = cp_pos(&lines, req_line.min(lines.len().saturating_sub(1)), req_char);
        let mut actions = Vec::new();
        if wants("quickfix") {
            for d in &analysis.diagnostics {
                if d.fixes.is_empty() { continue; }
                // diagnóstico na seleção/cursor?
                if req_line + 1 < d.line || req_line + 1 > d.end_line { continue; }
                if req_line + 1 == d.line && req_col_cp < d.col { continue; }
                if req_line + 1 == d.end_line && req_col_cp > d.end_col { continue; }
                let (s_line, s_char) = lsp_pos(&lines, d.line, d.col);
                let (e_line, e_char) = lsp_pos(&lines, d.end_line, d.end_col);
                let lsp_diag = json!({
                    "range": {"start": {"line": s_line, "character": s_char}, "end": {"line": e_line, "character": e_char}},
                    "severity": d.severity.lsp(),
                    "code": if d.code.is_empty() { Value::Null } else { json!(d.code) },
                    "source": "nebula-lint",
                    "message": d.message,
                });
                // Agrupa fixes por título (cada TextEdit isolada vira uma ação; o 1º é preferred quando múltiplos)
                for (i, fx) in d.fixes.iter().enumerate() {
                    let title = format!("Trocar por '{}'", fx.new_text);
                    let (es_line, es_char) = lsp_pos(&lines, fx.line, fx.col);
                    let (ee_line, ee_char) = lsp_pos(&lines, fx.end_line, fx.end_col);
                    actions.push(json!({
                        "title": title,
                        "kind": "quickfix",
                        "diagnostics": [lsp_diag.clone()],
                        "isPreferred": d.fixes.len() > 1 && i == 0,
                        "edit": {"changes": {uri.clone(): [{
                            "range": {"start": {"line": es_line, "character": es_char}, "end": {"line": ee_line, "character": ee_char}},
                            "newText": fx.new_text,
                        }]}}
                    }));
                }
            }
        }
        if wants("source.organizeImports") {
            let edits = organize_import_edits(&analysis, &lines);
            if !edits.is_empty() {
                let lsp_edits: Vec<Value> = edits.iter().map(|e| {
                    let (sl, sc) = lsp_pos(&lines, e.line, e.col);
                    let (el, ec) = lsp_pos(&lines, e.end_line, e.end_col);
                    json!({
                        "range": {"start": {"line": sl, "character": sc}, "end": {"line": el, "character": ec}},
                        "newText": e.new_text,
                    })
                }).collect();
                actions.push(json!({
                    "title": "Remover todas as importações não usadas",
                    "kind": "source.organizeImports",
                    "edit": {"changes": {uri: lsp_edits}}
                }));
            }
        }
        json!(actions)
    }
}

fn path_to_uri(path: &str) -> String {
    let norm = path.replace('\\', "/");
    if norm.starts_with('/') {
        format!("file://{}", norm)
    } else {
        format!("file:///{}", norm)
    }
}

fn organize_import_edits(analysis: &crate::Analysis, lines: &[&str]) -> Vec<crate::model::TextEdit> {
    use crate::model::TextEdit;
    let mut by_line: std::collections::HashMap<usize, Vec<String>> = std::collections::HashMap::new();
    let mut whole_lines: Vec<usize> = Vec::new();
    for d in &analysis.diagnostics {
        if d.code != "NEB204" { continue; }
        // nome entre aspas na mensagem: 'X' foi importado...
        let name = d.message.split('\'').nth(1).unwrap_or("").to_string();
        if d.message.contains("o módulo") {
            whole_lines.push(d.line);
        } else if !name.is_empty() {
            by_line.entry(d.line).or_default().push(name);
        }
    }
    let mut edits = Vec::new();
    for line_no in whole_lines {
        if line_no >= 1 && line_no <= lines.len() {
            edits.push(TextEdit { line: line_no, col: 1, end_line: line_no, end_col: lines[line_no - 1].chars().count() + 1, new_text: String::new() });
        }
    }
    for (line_no, names) in by_line {
        if line_no == 0 || line_no > lines.len() { continue; }
        let line = lines[line_no - 1].trim_end_matches('\r');
        // de modulo importar a, b / importar a, b de modulo / importar modulo
        let rest = line.trim_start();
        let indent_len = line.len() - rest.len();
        let indent: String = line.chars().take(indent_len).collect();
        // Forma invertida: de <modulo> importar <nomes>
        let inverted = rest.strip_prefix("de ").and_then(|a| {
            find_word(a, "importar").map(|pos| (a[..pos].trim().to_string(), a[pos + "importar".len()..].to_string()))
        });
        if let Some((module_part, names_part)) = inverted {
            let kept: Vec<&str> = names_part.split(',').map(|s| s.trim()).filter(|s| !s.is_empty() && !names.iter().any(|n| n == s)).collect();
            // Só edita se algum nome removido estava de fato na lista.
            let removed_any = names_part.split(',').any(|s| names.iter().any(|n| n == s.trim()));
            if removed_any {
                let new_text = if kept.is_empty() {
                    String::new()
                } else {
                    format!("{}de {} importar {}", indent, module_part, kept.join(", "))
                };
                edits.push(TextEdit { line: line_no, col: 1, end_line: line_no, end_col: line.chars().count() + 1, new_text });
            }
            continue;
        }
        let Some(after) = rest.strip_prefix("importar") else { continue };
        let after = after.trim();
        if let Some(de_pos) = find_word(after, "de") {
            let names_part = &after[..de_pos];
            let module_part = after[de_pos + 2..].trim();
            let kept: Vec<&str> = names_part.split(',').map(|s| s.trim()).filter(|s| !s.is_empty() && !names.iter().any(|n| n == s)).collect();
            let new_text = if kept.is_empty() {
                String::new()
            } else {
                format!("{}de {} importar {}", indent, module_part, kept.join(", "))
            };
            edits.push(TextEdit { line: line_no, col: 1, end_line: line_no, end_col: line.chars().count() + 1, new_text });
        } else {
            // importar modulo (namespace): remove a linha se o nome bate
            if names.iter().any(|n| after.starts_with(n.as_str())) {
                edits.push(TextEdit { line: line_no, col: 1, end_line: line_no, end_col: line.chars().count() + 1, new_text: String::new() });
            }
        }
    }
    edits
}

fn find_word(s: &str, word: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let w = word.as_bytes();
    let mut i = 0;
    while i + w.len() <= bytes.len() {
        if &bytes[i..i + w.len()] == w {
            let before_ok = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let after_ok = i + w.len() >= bytes.len() || !(bytes[i + w.len()].is_ascii_alphanumeric() || bytes[i + w.len()] == b'_');
            if before_ok && after_ok { return Some(i); }
        }
        i += 1;
    }
    None
}

fn make_item(label: &str, kind: u32, detail: &str, doc: Option<String>, sort: &str, insert: Option<&str>, snippet: bool, filter: Option<&str>) -> Value {
    let mut o = json!({"label": label, "kind": kind, "sortText": format!("{}{}", sort, label)});
    if !detail.is_empty() { o["detail"] = json!(detail); }
    if let Some(d) = doc { o["documentation"] = json!({"kind": "markdown", "value": d}); }
    if let Some(i) = insert {
        o["insertText"] = json!(i);
        if snippet { o["insertTextFormat"] = json!(2); }
    }
    if let Some(f) = filter { o["filterText"] = json!(f); }
    o
}

fn complete_items(analysis: &crate::Analysis, line_text: &str, col_cp: usize, line_1based: usize, _file: &str, available: &[(String, String)]) -> Vec<Value> {
    let prefix: String = line_text.chars().take(col_cp).collect();
    if lexical_state(&prefix) != "code" { return Vec::new(); }
    let scope = analysis.scope_at(line_1based, col_cp + 1);

    // importar ... — oferece os módulos DISPONÍVEIS (stdlib/disco/overlay),
    // não só os já importados no arquivo; e, se o módulo após `de` resolve,
    // também os nomes exportados por ele (o cliente filtra pelo texto).
    let trimmed = prefix.trim_start();
    // Forma invertida `de <modulo> importar <nomes>`: antes do `importar`,
    // oferece MÓDULOS; depois dele, só os EXPORTS daquele módulo.
    if trimmed == "de" || trimmed.starts_with("de ") {
        let after_de = trimmed[2..].trim_start();
        if let Some(imp_pos) = find_word(after_de, "importar") {
            let module_word = after_de[..imp_pos].trim();
            let mut items = Vec::new();
            if let Some(idx) = analysis.modules.get(module_word) {
                for (name, sym) in &idx.symbols {
                    items.push(make_item(name, completion_kind(&sym.kind), "", Some(describe_symbol(sym)), "1", None, false, None));
                }
            }
            return items;
        }
        let mut items = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (name, pth) in available {
            if seen.insert(name.clone()) {
                items.push(make_item(name, 9, &format!("módulo ({})", pth), None, "1", None, false, None));
            }
        }
        for (name, idx) in &analysis.modules {
            if seen.insert(name.clone()) {
                items.push(make_item(name, 9, &format!("módulo ({})", idx.path), None, "1", None, false, None));
            }
        }
        return items;
    }
    if trimmed.starts_with("importar") {
        let after = &trimmed["importar".len()..];
        let mut items = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (name, pth) in available {
            if seen.insert(name.clone()) {
                items.push(make_item(name, 9, &format!("módulo ({})", pth), None, "1", None, false, None));
            }
        }
        for (name, idx) in &analysis.modules {
            if seen.insert(name.clone()) {
                items.push(make_item(name, 9, &format!("módulo ({})", idx.path), None, "1", None, false, None));
            }
        }
        if let Some(de_pos) = find_word(after, "de") {
            let module_word = after[de_pos + 2..].trim();
            if let Some(idx) = analysis.modules.get(module_word) {
                for (name, sym) in &idx.symbols {
                    if seen.insert(name.clone()) {
                        items.push(make_item(name, completion_kind(&sym.kind), "", Some(describe_symbol(sym)), "1", None, false, None));
                    }
                }
            }
        }
        return items;
    }

    // anotações de tipo: cursor dentro da anotação (depois do último ':'
    // sem fechar parêntese nem entrar no corpo `=>`)
    let em_anotacao = prefix.rfind(':').map(|i| {
        let depois = &prefix[i + 1..];
        !depois.contains(')') && !depois.contains('(') && !depois.contains("=>")
    }).unwrap_or(false);
    let type_ctx = em_anotacao && (prefix.trim_start().starts_with("declarar") || prefix.contains("usando (") || prefix.contains('('));
    // `->` só é contexto de tipo se nenhum `=>` vier depois dele na linha:
    // em `funcao add(...) -> nulo => esse.__loads.` o cursor está no CORPO
    // (expressão), e o completion tem de ser de membros, não de tipos.
    let arrow_ctx = prefix.trim_end().ends_with("->") || match prefix.rfind("->") {
        Some(i) => !prefix[i..].contains("=>"),
        None => false,
    };
    let extende_ctx = find_word(&prefix, "extende").is_some();
    if type_ctx || arrow_ctx || extende_ctx {
        let word = word_before(&prefix, prefix.chars().count()).0;
        if word.contains('.') {
            let (module_name, _class_part) = word.rsplit_once('.').unwrap();
            if let Some(idx) = analysis.modules.get(module_name) {
                let mut items = Vec::new();
                for (name, sym) in &idx.symbols {
                    if sym.kind == crate::model::SymbolKind::Class {
                        items.push(make_item(name, 7, "classe", None, "1", None, false, None));
                    }
                }
                return items;
            }
            return Vec::new();
        }
        if extende_ctx && !type_ctx && !arrow_ctx {
            let mut items = Vec::new();
            for s in scope_chain_classes(analysis, scope) {
                items.push(make_item(&s, 7, "classe", None, "1", None, false, None));
            }
            return items;
        }
        let mut items = Vec::new();
        for t in ["número", "inteiro", "real", "texto", "string", "booleano", "nulo", "lista", "dicionário", "qualquer", "função", "classe"] {
            items.push(make_item(t, 22, "tipo", None, "3", None, false, None));
        }
        for s in scope_chain_classes(analysis, scope) {
            items.push(make_item(&s, 7, "classe", None, "1", None, false, None));
        }
        for (modname, idx) in &analysis.modules {
            for (name, sym) in &idx.symbols {
                if sym.kind == crate::model::SymbolKind::Class {
                    let label = format!("{}.{}", modname, name);
                    items.push(make_item(&label, 7, &format!("classe do módulo {}", modname), None, "2", None, false, Some(&label)));
                }
            }
        }
        return items;
    }

    // ponto de definição: nada
    let heads = ["função ", "funcao ", "classe "];
    for h in heads {
        if let Some(idx) = prefix.find(h) {
            let after_kw = &prefix[idx + h.len()..];
            if after_kw.chars().all(|c| is_ident(c)) && !after_kw.contains('(') && !after_kw.contains(' ') {
                return Vec::new();
            }
        }
    }
    if prefix.contains("para cada") {
        let after = &prefix[prefix.find("para cada").unwrap() + "para cada".len()..];
        if after.trim_start().chars().all(|c| is_ident(c) || c == ' ') && !after.contains(" em ") {
            return Vec::new();
        }
    }
    // declarar ...
    {
        let t = prefix.trim_start();
        if t.starts_with("declarar") {
            let after = t["declarar".len()..].trim_start();
            let word = word_before(after, after.chars().count()).0;
            if after.chars().all(|c| is_ident(c) || c == ' ') {
                if "constante".starts_with(&word) && !word.is_empty() {
                    return vec![make_item("constante", 14, "declarar constante", None, "1", None, false, None)];
                }
                if word.is_empty() {
                    return vec![make_item("constante", 14, "declarar constante", None, "1", None, false, None)];
                }
                return Vec::new();
            }
        }
    }

    // algo. — cadeia com chamadas: `Instante.agora().d` (parênteses
    // balanceados contam como parte do segmento anterior ao ponto).
    if let Some(dot) = prefix.rfind('.') {
        let before = &prefix[..dot];
        let bchars: Vec<char> = before.chars().collect();
        let mut start = bchars.len();
        // Espaço só continua a cadeia se estiver colado num '.' (`a .b`,
        // `a. b`); espaço comum encerra (senão `se prc.` virava o segmento
        // "se prc" e o ramo de membros nem disparava).
        while start > 0 && bchars[start - 1] == ' ' { start -= 1; }
        let mut depth = 0i32;
        while start > 0 {
            let c = bchars[start - 1];
            if c == ')' {
                depth += 1;
                start -= 1;
            } else if c == '(' {
                if depth == 0 { break; }
                depth -= 1;
                start -= 1;
            } else if depth > 0 {
                start -= 1;
            } else if is_ident(c) || c == '.' {
                start -= 1;
            } else if c == ' ' {
                let mut j = start - 1;
                while j > 0 && bchars[j - 1] == ' ' { j -= 1; }
                if j > 0 && bchars[j - 1] == '.' { start = j; } else { break; }
            } else {
                break;
            }
        }
        let tail: String = bchars[start..].iter().collect();
        // Divide nos pontos de profundidade 0 (segmentos podem ser `nome()`).
        let mut chain: Vec<String> = Vec::new();
        let mut atual = String::new();
        let mut d2 = 0i32;
        for c in tail.chars() {
            match c {
                '(' => { d2 += 1; atual.push(c); }
                ')' => { d2 -= 1; atual.push(c); }
                '.' if d2 == 0 => { chain.push(atual.trim().to_string()); atual = String::new(); }
                _ => atual.push(c),
            }
        }
        chain.push(atual.trim().to_string());
        chain.retain(|p| !p.is_empty());
        let last = chain.last().cloned().unwrap_or_default();
        let nome_last = last.split('(').next().unwrap_or("").trim();
        let word_ok = !nome_last.is_empty() && nome_last.chars().all(|c| is_ident(c));
        if word_ok && !chain.is_empty() {
            return member_items(&chain, analysis, scope);
        }
    }

    // geral
    let mut items: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut sc = scope;
    let mut depth = 0;
    while let Some(scope_ref) = sc {
        for sym in &scope_ref.symbols {
            if seen.insert(sym.name.clone()) {
                let kind = completion_kind(&sym.kind);
                let detail = match sym.kind {
                    crate::model::SymbolKind::Function | crate::model::SymbolKind::Method => signature_of(sym),
                    crate::model::SymbolKind::Class => "classe".to_string(),
                    crate::model::SymbolKind::ModuleScope | crate::model::SymbolKind::Import => "módulo".to_string(),
                    _ => sym.ty.clone().or_else(|| sym.annotation.clone()).unwrap_or_default(),
                };
                let doc = if matches!(sym.kind, crate::model::SymbolKind::Function | crate::model::SymbolKind::Method | crate::model::SymbolKind::Class) {
                    Some(describe_symbol(sym))
                } else { None };
                items.push(make_item(&sym.name, kind, &detail, doc, &depth.to_string(), None, false, None));
            }
        }
        sc = scope_ref.parent.and_then(|pid| analysis.scopes.iter().find(|s| s.id == pid));
        depth += 1;
    }
    let specs: std::collections::HashMap<&str, &nebrt::builtins::NativeSpec> =
        nebrt::builtins::native_specs().iter().map(|sp| (sp.name, sp)).collect();
    for b in BUILTIN_NAMES_LSP {
        if seen.insert(b.to_string()) {
            match specs.get(b) {
                Some(sp) => items.push(make_item(b, 3, sp.signature, Some(sp.doc.to_string()), "5", None, false, None)),
                None => items.push(make_item(b, 3, "nativo", None, "5", None, false, None)),
            }
        }
    }
    for kw in KEYWORDS {
        if seen.insert(kw.to_string()) {
            items.push(make_item(kw, 14, "", None, "6", None, false, None));
        }
    }
    for (label, trigger, body) in SNIPPETS {
        items.push(make_item(label, 15, "trecho de código", None, "7", Some(body), true, Some(trigger)));
    }
    items
}

fn scope_chain_classes(analysis: &crate::Analysis, scope: Option<&crate::model::Scope>) -> Vec<String> {
    // Classes visíveis subindo a cadeia de escopos até o módulo — o
    // escopo imediato costuma ser o da classe/função (sem classes nele),
    // foi o que fazia `extende <cursor>` e `-> <cursor>` voltarem vazios
    // de classes locais. Import nomeado de classe também conta como tipo.
    let mut out = Vec::new();
    let mut sc = scope;
    while let Some(s) = sc {
        for sym in &s.symbols {
            if sym.kind == crate::model::SymbolKind::Class && !out.contains(&sym.name) {
                out.push(sym.name.clone());
            }
            if sym.kind == crate::model::SymbolKind::Import && !out.contains(&sym.name) {
                for idx in analysis.modules.values() {
                    if let Some(ms) = idx.symbols.get(&sym.name) {
                        if ms.kind == crate::model::SymbolKind::Class { out.push(sym.name.clone()); break; }
                    }
                }
            }
        }
        sc = s.parent.and_then(|pid| analysis.scopes.iter().find(|x| x.id == pid));
    }
    out
}

/// Resolve cadeias com chamadas (`Instante.agora().d`, `obj.metodo().x`):
/// segue o tipo de retorno de cada chamada até a classe final.
/// Resolve cadeia com chamadas (`f.ler().`, `Instante.agora().d`) pelo
/// nome do tipo final — que pode ser embutido (`texto`, `lista`, ...),
/// caso em que NÃO há símbolo de classe (o chamador mapeia p/ builtin).
fn resolve_call_chain(analysis: &crate::Analysis, scope: Option<&crate::model::Scope>, chain: &[String]) -> Option<String> {
    let first = &chain[0];
    let mut cur_name: String = if first == "esse" {
        let sc = scope?;
        method_class_of(analysis, sc)?
    } else if let Some(sym) = lookup_in_scope(analysis, scope, first) {
        if sym.kind == crate::model::SymbolKind::Class {
            sym.name.clone()
        } else {
            let ty = sym.ty.clone().or_else(|| sym.annotation.clone())?;
            type_class_candidate(&ty).to_string()
        }
    } else {
        first.clone()
    };
    for seg in &chain[1..] {
        let is_call = seg.contains('(');
        let name = seg.split('(').next().unwrap_or("").trim();
        if name.is_empty() { return None; }
        if !is_call { return None; }
        // método (com herança) na classe corrente
        let mut found: Option<crate::model::Symbol> = None;
        let mut c = find_class_symbol(analysis, &cur_name)?;
        for _ in 0..64 {
            let ci = c.class_info.clone()?;
            if let Some(m) = ci.methods.get(name) { found = Some(m.clone()); break; }
            let parent = ci.parent.clone()?;
            c = find_class_symbol(analysis, &parent)?;
        }
        let m = found?;
        cur_name = match &m.return_type {
            Some(r) => type_class_candidate(r).to_string(),
            None => {
                if name == "construtor" || name == "principal" { cur_name.clone() } else { return None; }
            }
        };
    }
    Some(cur_name)
}

/// Tipo registrado de um atributo (subindo pela herança), como nome de classe.
fn field_type_name(analysis: &crate::Analysis, class_name: &str, field: &str) -> Option<String> {
    let mut cur = find_class_symbol(analysis, class_name)?;
    for _ in 0..64 {
        let ci = cur.class_info.clone()?;
        if let Some(ft) = ci.attr_types.get(field) {
            return Some(type_class_candidate(ft).to_string());
        }
        let parent = ci.parent.clone()?;
        cur = find_class_symbol(analysis, &parent)?;
    }
    None
}

/// Membros da classe de um campo: resolve o tipo do atributo e lista os
/// membros dessa classe (completion de `esse.campo.` / `obj.campo.`).
/// Campo de tipo embutido (`lista[Process]?`, `texto`, ...) cai para os
/// membros builtin do tipo — sem classe para encontrar.
fn field_member_items(analysis: &crate::Analysis, class_name: &str, field: &str) -> Option<Vec<Value>> {
    let ft = field_type_name(analysis, class_name, field)?;
    match find_class_symbol(analysis, &ft) {
        Some(fsym) => Some(class_member_items(&analysis.modules, analysis, &fsym, true, false)),
        None => match ft.as_str() {
            "lista" => Some(builtin_member_items(Some("list"))),
            "texto" | "string" => Some(builtin_member_items(Some("string"))),
            "dicionário" => Some(builtin_member_items(Some("dict"))),
            _ => None,
        },
    }
}

fn member_items(chain: &[String], analysis: &crate::Analysis, scope: Option<&crate::model::Scope>) -> Vec<Value> {
    if chain.is_empty() { return Vec::new(); }
    // Cadeia com chamada no meio/fim: resolve pelo tipo de retorno.
    if chain.len() > 1 && chain[1..].iter().any(|s| s.contains('(')) {
        if let Some(type_name) = resolve_call_chain(analysis, scope, chain) {
            match type_name.as_str() {
                "lista" => return builtin_member_items(Some("list")),
                "texto" | "string" => return builtin_member_items(Some("string")),
                "dicionário" => return builtin_member_items(Some("dict")),
                "inteiro" | "real" | "número" | "numero" | "booleano" | "nulo" => return Vec::new(),
                _ => {
                    if let Some(csym) = find_class_symbol(analysis, &type_name) {
                        return class_member_items(&analysis.modules, analysis, &csym, true, false);
                    }
                }
            }
        }
        return builtin_member_items(None);
    }
    let first = &chain[0];
    if first.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) { return Vec::new(); }
    if first == "super" && chain.len() == 1 {
        // métodos da superclasse do método atual
        if let Some(sc) = scope {
            if sc.kind == crate::model::ScopeKind::Function {
                if let Some(cn) = method_class_of(analysis, sc) {
                    if let Some(sym) = analysis.definitions.iter().find(|s| s.name == cn && s.kind == crate::model::SymbolKind::Class) {
                        if let Some(ci) = &sym.class_info {
                            if let Some(parent) = &ci.parent {
                                if let Some(psym) = analysis.definitions.iter().find(|s| s.name == *parent && s.kind == crate::model::SymbolKind::Class) {
                                    return class_member_items(&analysis.modules, analysis, psym, true, true);
                                }
                                // superclasse em módulo importado
                                for (_mn, idx) in &analysis.modules {
                                    if let Some(psym) = idx.symbols.get(parent) {
                                        return class_member_items(&analysis.modules, analysis, psym, true, true);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        return Vec::new();
    }
    // símbolo no escopo (cadeia inteira)
    let sym = lookup_in_scope(analysis, scope, first);
    let Some(sym) = sym else {
        if BUILTIN_NAMES_LSP.contains(&first.as_str()) {
            return builtin_member_items(None);
        }
        return Vec::new();
    };
    match &sym.kind {
        crate::model::SymbolKind::ModuleScope | crate::model::SymbolKind::Import => {
            let modname = sym.ty.clone().and_then(|t| t.strip_prefix("módulo ").map(|s| s.to_string()));
            match modname {
                Some(modname) => {
                    // namespace (alias ou import bare): modulo.X
                    if let Some(idx) = analysis.modules.get(&modname) {
                        if chain.len() == 1 {
                            let mut items = Vec::new();
                            for (name, msym) in &idx.symbols {
                                let kind = completion_kind(&msym.kind);
                                let detail = if msym.kind == crate::model::SymbolKind::Class { "classe".to_string() } else { signature_of(msym) };
                                items.push(make_item(name, kind, &detail, Some(describe_symbol(msym)), "2", None, false, None));
                            }
                            return items;
                        }
                        if let Some(member) = idx.symbols.get(&chain[1]) {
                            if member.kind == crate::model::SymbolKind::Class && chain.len() == 2 {
                                return class_member_items(&analysis.modules, analysis, member, true, false);
                            }
                        }
                    }
                    Vec::new()
                }
                None => {
                    // Import NOMEADO (`de sistema importar Sistema`): o símbolo
                    // é o exportado, não o módulo — resolve nos índices.
                    // (Antes usava o nome importado como chave de módulo e
                    // `Sistema.` sempre voltava vazio.)
                    for (_mn, idx) in &analysis.modules {
                        if let Some(msym) = idx.symbols.get(&sym.name) {
                            if msym.kind == crate::model::SymbolKind::Class && chain.len() == 1 {
                                return class_member_items(&analysis.modules, analysis, msym, true, false);
                            }
                            return Vec::new();
                        }
                    }
                    Vec::new()
                }
            }
        }
        crate::model::SymbolKind::Class => {
            if chain.len() == 1 {
                class_member_items(&analysis.modules, analysis, &sym, true, false)
            } else { Vec::new() }
        }
        _ => {
            if chain.len() == 2 {
                // `esse.campo.` / `obj.campo.`: membros da classe do campo
                // (tipo vem de attr_types, registrado pelo walk a partir de
                // `declarar campo` e de `esse.campo = ...` no construtor).
                let base_ty: Option<String> = if first == "esse" {
                    scope.and_then(|sc| method_class_of(analysis, sc))
                } else {
                    sym.ty.clone().or_else(|| sym.annotation.clone()).as_deref().map(|t| type_class_candidate(t).to_string())
                };
                if let Some(bt) = base_ty {
                    if let Some(items) = field_member_items(analysis, &bt, &chain[1]) { return items; }
                }
                return Vec::new();
            }
            if chain.len() > 1 { return Vec::new(); }
            if first == "esse" {
                if let Some(sc) = scope {
                    if let Some(cn) = method_class_of(analysis, sc) {
                        if let Some(csym) = analysis.definitions.iter().find(|s| s.name == cn && s.kind == crate::model::SymbolKind::Class) {
                            return class_member_items(&analysis.modules, analysis, csym, false, true);
                        }
                    }
                }
                return Vec::new();
            }
            let ty = sym.ty.clone().or_else(|| sym.annotation.clone());
            match ty.as_deref().map(type_class_candidate) {
                Some("lista") => builtin_member_items(Some("list")),
                Some("texto") | Some("string") => builtin_member_items(Some("string")),
                Some("dicionário") => builtin_member_items(Some("dict")),
                Some(t) => {
                    if let Some(csym) = analysis.definitions.iter().find(|s| s.name == t && s.kind == crate::model::SymbolKind::Class) {
                        return class_member_items(&analysis.modules, analysis, csym, true, false);
                    }
                    for (_mn, idx) in &analysis.modules {
                        if let Some(csym) = idx.symbols.get(t) {
                            return class_member_items(&analysis.modules, analysis, csym, true, false);
                        }
                    }
                    builtin_member_items(None)
                }
                None => builtin_member_items(None),
            }
        }
    }
}

impl Server {
    fn word_at_cursor(&self, uri: &str, params: &Value) -> Option<(usize, usize, Vec<String>, String)> {
        let (line0, col_cp, lines) = self.position_in(uri, params);
        let line_text = lines.get(line0).cloned().unwrap_or_default();
        let (word, start) = word_before(&line_text, col_cp);
        if word.is_empty() { return None; }
        Some((line0, start, lines, word))
    }

    fn find_symbol(&self, analysis: &crate::Analysis, word: &str) -> Option<(crate::model::Symbol, Option<String>)> {
        for sym in &analysis.definitions {
            if sym.name == word { return Some((sym.clone(), None)); }
        }
        for (_mn, idx) in &analysis.modules {
            if let Some(sym) = idx.symbols.get(word) {
                return Some((sym.clone(), Some(idx.path.clone())));
            }
        }
        None
    }

    fn on_references(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some((line0, _start, _lines, word)) = self.word_at_cursor(&uri, params) else { return json!([]) };
        let Some((text, analysis)) = self.analysis_usable(&uri, line0) else { return json!([]) };
        // definição local?
        let local_def = analysis.definitions.iter().find(|s| s.name == word).cloned();
        if local_def.is_none() && self.find_symbol(&analysis, &word).is_none() {
            return json!([]);
        }
        let raw_lines: Vec<&str> = text.split('\n').collect();
        let mut locs = Vec::new();
        if let Some(def) = &local_def {
            let st = lsp_pos(&raw_lines, def.line, def.col);
            let en = (st.0, st.1 + word.chars().count());
            locs.push(json!({"uri": uri, "range": {"start": {"line": st.0, "character": st.1}, "end": {"line": en.0, "character": en.1}}}));
        }
        if let Some(refs) = analysis.references.get(&word) {
            for r in refs {
                let st = lsp_pos(&raw_lines, r.line, r.col);
                let en = (st.0, st.1 + word.chars().count());
                locs.push(json!({"uri": uri, "range": {"start": {"line": st.0, "character": st.1}, "end": {"line": en.0, "character": en.1}}}));
            }
        }
        json!(locs)
    }

    fn prepare_range(&self, uri: &str, params: &Value) -> Option<(String, usize, usize, Vec<String>)> {
        let (line0, start, lines, word) = self.word_at_cursor(uri, params)?;
        if BUILTIN_NAMES_LSP.contains(&word.as_str()) { return None; }
        let (_text, analysis) = self.analysis_usable(uri, line0)?;
        if self.find_symbol(&analysis, &word).is_none() { return None; }
        Some((word, line0, start, lines))
    }

    fn on_prepare_rename(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some((word, line0, start, lines)) = self.prepare_range(&uri, params) else { return Value::Null };
        let raw: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
        let st = lsp_pos(&raw, line0 + 1, start + 1);
        let en = (st.0, st.1 + word.chars().count());
        json!({"range": {"start": {"line": st.0, "character": st.1}, "end": {"line": en.0, "character": en.1}}, "placeholder": word})
    }

    fn on_rename(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let new_name = params.get("newName").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if new_name.is_empty() || !new_name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Value::Null;
        }
        let Some((word, line0, _start, _lines)) = self.prepare_range(&uri, params) else { return Value::Null };
        let Some((text, analysis)) = self.analysis_usable(&uri, line0) else { return Value::Null };
        let raw_lines: Vec<&str> = text.split('\n').collect();
        let mut changes: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
        let mut push_edit = |uri_s: &str, lines: &[&str], line: usize, col: usize| {
            let st = lsp_pos(lines, line, col);
            let en = (st.0, st.1 + word.chars().count());
            changes.entry(uri_s.to_string()).or_default().push(json!({
                "range": {"start": {"line": st.0, "character": st.1}, "end": {"line": en.0, "character": en.1}},
                "newText": new_name,
            }));
        };
        // definição local + usos neste arquivo
        let mut cross_file: Option<String> = None;
        if let Some(def) = analysis.definitions.iter().find(|s| s.name == word).cloned() {
            push_edit(&uri, &raw_lines, def.line, def.col);
        } else if let Some((_sym, file)) = self.find_symbol(&analysis, &word) {
            cross_file = file;
        }
        if let Some(refs) = analysis.references.get(&word) {
            for r in refs { push_edit(&uri, &raw_lines, r.line, r.col); }
        }
        if let Some(path) = &cross_file {
            let other_text = self.text_of_file(path);
            let other_uri = path_to_uri(path);
            let overlay = self.overlay();
            let other = analyze_text(path, &other_text, &overlay);
            let olines: Vec<&str> = other_text.split('\n').collect();
            if let Some(def) = other.definitions.iter().find(|s| s.name == word).cloned() {
                let st = lsp_pos(&olines, def.line, def.col);
                let en = (st.0, st.1 + word.chars().count());
                changes.entry(other_uri.clone()).or_default().push(json!({
                    "range": {"start": {"line": st.0, "character": st.1}, "end": {"line": en.0, "character": en.1}},
                    "newText": new_name,
                }));
            }
            if let Some(refs) = other.references.get(&word) {
                for r in refs {
                    let st = lsp_pos(&olines, r.line, r.col);
                    let en = (st.0, st.1 + word.chars().count());
                    changes.entry(other_uri.clone()).or_default().push(json!({
                        "range": {"start": {"line": st.0, "character": st.1}, "end": {"line": en.0, "character": en.1}},
                        "newText": new_name,
                    }));
                }
            }
        }
        json!({"changes": changes})
    }

    fn on_signature_help(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (line0, col_cp, lines) = self.position_in(&uri, params);
        let line_text = lines.get(line0).cloned().unwrap_or_default();
        let chars: Vec<char> = line_text.chars().collect();
        let mut depth = 0i32;
        let mut open_idx: Option<usize> = None;
        let mut i = col_cp.min(chars.len());
        while i > 0 {
            i -= 1;
            match chars[i] {
                ')' | ']' | '}' => depth += 1,
                '(' | '[' | '{' => {
                    if depth == 0 { open_idx = Some(i); break; }
                    depth -= 1;
                }
                _ => {}
            }
        }
        let Some(open) = open_idx else { return Value::Null };
        let before: String = chars[..open].iter().collect();
        let fname = word_before(&before, before.chars().count()).0;
        if fname.is_empty() { return Value::Null; }
        let inner: String = chars[open + 1..col_cp.min(chars.len())].iter().collect();
        let mut active = 0usize;
        let mut d2 = 0i32;
        for c in inner.chars() {
            match c {
                '(' | '[' | '{' => d2 += 1,
                ')' | ']' | '}' => d2 -= 1,
                ',' if d2 == 0 => active += 1,
                _ => {}
            }
        }
        let Some((_text, analysis)) = self.analysis_usable(&uri, line0) else { return Value::Null };
        let sym = self.find_symbol(&analysis, &fname).map(|(s, _)| s);
        let Some(sym) = sym else { return Value::Null };
        if !matches!(sym.kind, crate::model::SymbolKind::Function | crate::model::SymbolKind::Method) { return Value::Null; }
        let sig = signature_of(&sym);
        let mut params_json: Vec<Value> = Vec::new();
        for pi in 0..sym.params.len() {
            let mut label = sym.params[pi].clone();
            if let Some(Some(ty)) = sym.param_types.get(pi) { label += &format!(": {}", ty); }
            label += &param_default_suffix(&sym, pi);
            params_json.push(json!({"label": label}));
        }
        let active_clamped = if params_json.is_empty() { 0 } else { active.min(params_json.len() - 1) };
        json!({
            "signatures": [{"label": format!("{}{}", fname, sig), "parameters": params_json}],
            "activeSignature": 0,
            "activeParameter": active_clamped,
        })
    }

    fn on_formatting(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some(text) = self.documents.get(&uri).cloned() else { return json!([]) };
        let path = uri_to_path(&uri).unwrap_or_else(|| uri.clone());
        // Mesmo código do `neb fmt` (nebrt::fmt::format_program).
        let toks = match nebrt::lexer::Lexer::new(&path, &text).tokenize() {
            Ok(t) => t,
            Err(_) => return json!([]),
        };
        let mut parser = nebrt::parser::Parser::new_with_file(toks, &path);
        let ast = match parser.parse() {
            Ok(a) => a,
            Err(_) => return json!([]),
        };
        let formatted = nebrt::fmt::format_program(&ast);
        if formatted == text { return json!([]); }
        let lines: Vec<&str> = text.split('\n').collect();
        let last_line = lines.len().saturating_sub(1);
        let last_char = lines.last().map(|l| l.trim_end_matches('\r').chars().count()).unwrap_or(0);
        json!([{
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": last_line, "character": last_char}},
            "newText": formatted,
        }])
    }


    fn on_semantic_tokens(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some((_text, analysis)) = self.analysis_usable(&uri, 0) else { return json!({"data": []}) };
        let text = self.documents.get(&uri).cloned().unwrap_or_default();
        let raw: Vec<&str> = text.split('\n').collect();
        // (line0, col_utf16, len_utf16, token_type)
        // legend: 0 function, 1 method, 2 class, 3 variable, 4 parameter, 5 type, 6 keyword, 7 string, 8 number
        let mut toks: Vec<(usize, usize, usize, u32)> = Vec::new();
        let mut push_tok = |line: usize, col: usize, len: usize, ty: u32, toks: &mut Vec<(usize, usize, usize, u32)>| {
            let (l0, c16) = lsp_pos(&raw, line, col);
            toks.push((l0, c16, len, ty));
        };
        for sym in &analysis.definitions {
            let ty = match sym.kind {
                crate::model::SymbolKind::Function => 0,
                crate::model::SymbolKind::Method => 1,
                crate::model::SymbolKind::Class | crate::model::SymbolKind::Enum => 2,
                crate::model::SymbolKind::Parameter => 4,
                crate::model::SymbolKind::Field => 3,
                _ => 3,
            };
            let len = sym.name.chars().count();
            push_tok(sym.line, sym.col, len_utf16_of(&sym.name), ty, &mut toks);
            let _ = len;
        }
        // tipos anotados nos símbolos
        for sym in &analysis.definitions {
            if let Some(ann) = &sym.annotation {
                let base = ann.split('[').next().unwrap_or(ann);
                // coluna do tipo: depois do nome + ':' — aproximação via busca na linha
                if let Some(line_text) = raw.get(sym.line.saturating_sub(1)) {
                    if let Some(idx) = line_text.find(base) {
                        let col_cp = line_text[..idx].chars().count() + 1;
                        push_tok(sym.line, col_cp, len_utf16_of(base), 5, &mut toks);
                    }
                }
            }
        }
        toks.sort();
        toks.dedup();
        let mut data: Vec<u32> = Vec::new();
        let mut prev_line = 0usize;
        let mut prev_char = 0usize;
        for (l, c, len, ty) in toks {
            let d_line = l - prev_line;
            let d_char = if d_line == 0 { c - prev_char } else { c };
            data.extend_from_slice(&[d_line as u32, d_char as u32, len as u32, ty, 0]);
            prev_line = l;
            prev_char = c;
        }
        json!({"data": data})
    }

    fn on_document_highlight(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some((line0, _s, _l, word)) = self.word_at_cursor(&uri, params) else { return Value::Null };
        let Some((text, analysis)) = self.analysis_usable(&uri, line0) else { return Value::Null };
        if self.find_symbol(&analysis, &word).is_none() { return Value::Null; }
        let raw: Vec<&str> = text.split('\n').collect();
        let mut out = Vec::new();
        let mut push = |line: usize, col: usize, kind: u32, out: &mut Vec<Value>| {
            let st = lsp_pos(&raw, line, col);
            let en = (st.0, st.1 + word.chars().count());
            out.push(json!({"range": {"start": {"line": st.0, "character": st.1}, "end": {"line": en.0, "character": en.1}}, "kind": kind}));
        };
        if let Some(def) = analysis.definitions.iter().find(|s| s.name == word) {
            push(def.line, def.col, 2, &mut out);
        }
        if let Some(refs) = analysis.references.get(&word) {
            for r in refs { push(r.line, r.col, 3, &mut out); }
        }
        json!(out)
    }

    fn on_folding_range(&mut self, params: &Value) -> Value {
        let uri = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let text = self.documents.get(uri.as_str()).cloned().unwrap_or_default();
        let lines: Vec<&str> = text.split('\n').collect();
        // indent-based: bloco abre com linha terminando em então/faça ou sendo
        // tentar/classe/função; fecha no `fim` correspondente (indent igual).
        let mut out = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let t = line.trim_end_matches('\r');
            let trimmed = t.trim();
            if trimmed == "fim" {
                if let Some(start) = stack.pop() {
                    if i > start + 1 {
                        out.push(json!({"startLine": start, "endLine": i - 1}));
                    }
                }
                continue;
            }
            if opens_block(t) {
                stack.push(i);
            }
        }
        json!(out)
    }

    fn on_workspace_symbol(&mut self, params: &Value) -> Value {
        let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
        let mut out = Vec::new();
        for (uri, text) in self.documents.clone() {
            let path = uri_to_path(&uri).unwrap_or_else(|| uri.clone());
            let overlay = self.overlay();
            let analysis = analyze_text(&path, &text, &overlay);
            let raw: Vec<&str> = text.split('\n').collect();
            for sym in &analysis.definitions {
                if !query.is_empty() && !sym.name.to_lowercase().contains(&query) { continue; }
                if matches!(sym.kind, crate::model::SymbolKind::Parameter | crate::model::SymbolKind::ModuleScope) { continue; }
                let st = lsp_pos(&raw, sym.line, sym.col);
                let en = (st.0, st.1 + sym.name.chars().count());
                out.push(json!({
                    "name": sym.name,
                    "kind": symbol_lsp_kind(&sym.kind),
                    "location": {"uri": uri, "range": {"start": {"line": st.0, "character": st.1}, "end": {"line": en.0, "character": en.1}}},
                }));
            }
        }
        json!(out)
    }

}

/// Primeiro ramo de um tipo (união/opcional) sem parâmetros: candidata a classe.
fn type_class_candidate(t: &str) -> &str {
    let first = t.split(" ou ").next().unwrap_or(t).trim();
    let first = first.strip_suffix('?').unwrap_or(first).trim();
    first.split('[').next().unwrap_or(first).trim()
}

fn find_class_symbol(analysis: &crate::Analysis, name: &str) -> Option<crate::model::Symbol> {
    if let Some(s) = analysis.definitions.iter().find(|s| s.name == name && s.kind == crate::model::SymbolKind::Class) {
        return Some(s.clone());
    }
    for idx in analysis.modules.values() {
        if let Some(s) = idx.symbols.get(name) {
            if s.kind == crate::model::SymbolKind::Class { return Some(s.clone()); }
        }
    }
    None
}

/// Markdown do hover de `cadeia.membro`: resolve a cadeia inteira
/// (`esse.__loads.empurrar`, `obj.campo.metodo`) salto a salto — campo via
/// `attr_types` — e mostra o membro final (método ou atributo), seguindo
/// herança; classes locais ou importadas.
fn member_markdown(analysis: &crate::Analysis, line0: usize, col_cp: usize, chain: &[String], member: &str) -> Option<String> {
    let scope = analysis.scope_at(line0 + 1, col_cp + 1);
    let first = chain.first()?;
    let mut class_name: String = if first == "esse" {
        method_class_of(analysis, scope?)?
    } else {
        let sym = lookup_in_scope(analysis, scope, first)?;
        if sym.kind == crate::model::SymbolKind::Class {
            first.clone()
        } else if sym.kind == crate::model::SymbolKind::Import {
            // nome importado de classe (ex.: `Pilha.metodo`)
            let mut found = None;
            for idx in analysis.modules.values() {
                if let Some(ms) = idx.symbols.get(first) {
                    if ms.kind == crate::model::SymbolKind::Class { found = Some(first.clone()); break; }
                }
            }
            found?
        } else {
            let ty = sym.ty.clone().or_else(|| sym.annotation.clone())?;
            type_class_candidate(&ty).to_string()
        }
    };
    for seg in &chain[1..] {
        class_name = field_type_name(analysis, &class_name, seg)?;
    }
    let mut cur = match find_class_symbol(analysis, &class_name) {
        Some(c) => c,
        None => return builtin_member_markdown(&class_name, member),
    };
    for _ in 0..64 {
        let ci = cur.class_info.clone()?;
        if let Some(m) = ci.methods.get(member) {
            return Some(describe_symbol(m));
        }
        if ci.attributes.iter().any(|a| a == member) {
            return Some(format!("```nebula\natributo {} de {}\n```", member, cur.name));
        }
        let parent = ci.parent.clone()?;
        cur = find_class_symbol(analysis, &parent)?;
    }
    None
}

fn method_class_of(analysis: &crate::Analysis, scope: &crate::model::Scope) -> Option<String> {
    // O símbolo do método é registrado no escopo da CLASSE (scope_id do
    // pai), enquanto o cursor está no escopo da FUNÇÃO (filho dele, com o
    // mesmo nome). Casar scope_id == id da função nunca funcionava.
    let mut sc = Some(scope);
    while let Some(s) = sc {
        if s.kind == crate::model::ScopeKind::Function {
            if let Some(pid) = s.parent {
                for sym in &analysis.definitions {
                    if sym.kind == crate::model::SymbolKind::Method && sym.scope_id == pid && sym.name == s.name {
                        return sym.owner_class.clone();
                    }
                }
            }
        }
        sc = s.parent.and_then(|pid| analysis.scopes.iter().find(|x| x.id == pid));
    }
    None
}

fn lookup_in_scope(analysis: &crate::Analysis, scope: Option<&crate::model::Scope>, name: &str) -> Option<crate::model::Symbol> {
    let mut sc = scope;
    while let Some(s) = sc {
        for sym in &s.symbols {
            if sym.name == name { return Some(sym.clone()); }
        }
        sc = s.parent.and_then(|pid| analysis.scopes.iter().find(|x| x.id == pid));
    }
    analysis.definitions.iter().find(|s| s.name == name && matches!(s.kind, crate::model::SymbolKind::Class | crate::model::SymbolKind::ModuleScope | crate::model::SymbolKind::Import)).cloned()
}

/// Hover de membro de tipo embutido (`lista.colocar`, `texto.limpar`):
/// as listas são só nomes (sem assinatura registrada), então o hover é
/// mínimo — melhor que nada quando a cadeia resolve para um tipo builtin.
fn builtin_member_markdown(type_name: &str, member: &str) -> Option<String> {
    let (list, label): (&[&str], &str) = match type_name {
        "lista" => (LIST_MEMBERS, "lista"),
        "texto" | "string" => (STRING_MEMBERS, "texto"),
        "dicionário" => (DICT_MEMBERS, "dicionário"),
        _ => return None,
    };
    if list.contains(&member) {
        Some(format!("```nebula\nmétodo {} de {}\n```", member, label))
    } else {
        None
    }
}

fn builtin_member_items(group: Option<&str>) -> Vec<Value> {
    let mut items = Vec::new();
    let mut push = |names: &[&str], label: &str, sort: &str, items: &mut Vec<Value>| {
        for n in names {
            items.push(make_item(n, 2, label, None, sort, None, false, None));
        }
    };
    match group {
        Some("list") => push(LIST_MEMBERS, "lista", "2", &mut items),
        Some("string") => push(STRING_MEMBERS, "string", "2", &mut items),
        Some("dict") => push(DICT_MEMBERS, "dicionário", "2", &mut items),
        _ => {
            push(&["tamanho"], "qualquer valor", "3", &mut items);
            push(LIST_MEMBERS, "lista", "2", &mut items);
            push(STRING_MEMBERS, "string", "2", &mut items);
            push(DICT_MEMBERS, "dicionário", "2", &mut items);
        }
    }
    items
}

fn class_member_items(
    modules: &HashMap<String, crate::ModuleIndex>,
    analysis: &crate::Analysis,
    class_sym: &crate::model::Symbol,
    skip_ctor: bool,
    include_private: bool,
) -> Vec<Value> {
    let mut items = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    // cadeia de herança via definitions + módulos
    let mut cur: Option<crate::model::Symbol> = Some(class_sym.clone());
    let mut first = true;
    let mut guard = 0;
    while let Some(sym) = cur.clone() {
        guard += 1;
        if guard > 64 { break; }
        if let Some(ci) = &sym.class_info {
            let origin = if first { String::new() } else { format!("herdado de {}", sym.name) };
            let sort = if first { "1" } else { "2" };
            for (mname, msym) in &ci.methods {
                if seen.contains(mname) { continue; }
                if skip_ctor && (mname == "principal" || mname == "construtor") { continue; }
                if !include_private && mname.starts_with('_') { continue; }
                seen.insert(mname.clone());
                let detail = format!("{}{}", signature_of(msym), if origin.is_empty() { String::new() } else { format!("  ({})", origin) });
                items.push(make_item(mname, 2, &detail, Some(describe_symbol(msym)), sort, None, false, None));
            }
            for attr in &ci.attributes {
                if !include_private && attr.starts_with('_') { continue; }
                if seen.insert(attr.clone()) {
                    items.push(make_item(attr, 5, if origin.is_empty() { "atributo" } else { &origin }, None, sort, None, false, None));
                }
            }
            let parent_name = ci.parent.clone();
            cur = parent_name.and_then(|p| {
                analysis.definitions.iter().find(|s| s.name == p && s.kind == crate::model::SymbolKind::Class).cloned()
                    .or_else(|| modules.values().find_map(|idx| idx.symbols.get(&p).cloned()))
            });
        }
        first = false;
    }
    items
}



fn len_utf16_of(s: &str) -> usize {
    s.chars().map(|c| if (c as u32) > 0xFFFF { 2 } else { 1 }).sum()
}

fn opens_block(line: &str) -> bool {
    let t = line.trim_end();
    let first = t.trim_start();
    if t.ends_with("então") || t.ends_with("entao") || t.ends_with("faça") || t.ends_with("faca") { return true; }
    if first.starts_with("tentar") || first.starts_with("classe") || first.starts_with("enum") { return true; }
    if (first.starts_with("função") || first.starts_with("funcao")) && !t.contains("=>") { return true; }
    if first.starts_with("construtor") && !t.contains("=>") { return true; }
    false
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
        let rotulo: String = match req.get("method").and_then(|m| m.as_str()) {
            Some(m) => {
                let id = req.get("id").map(|v| v.to_string()).unwrap_or_else(|| "-".to_string());
                format!("{} id={}", m, id)
            }
            None => format!("resposta-do-cliente id={}", req.get("id").map(|v| v.to_string()).unwrap_or_else(|| "-".to_string())),
        };
        if log_requests() { log(&format!("-> {}", rotulo)); }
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
        let n_out = out_msgs.len();
        for m in out_msgs {
            writer(m, &mut stdout);
        }
        if log_requests() { log(&format!("<- {} concluído ({} msg)", rotulo, n_out)); }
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
    // Testes que mexem em NEB_STDLIB (processo inteiro) precisam rodar
    // serializados — senão um sobrescreve o stdlib temporário do outro.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    fn import_completion_lists_available_modules() {
        // Regressão: `importar ` oferecia só módulos já importados no
        // arquivo (mapa vazio = nada). Deve listar os módulos disponíveis
        // em disco (via NEB_STDLIB) e, após `de <modulo>`, os exportados.
        let dir = std::env::temp_dir().join(format!("neb_lsp_impmod_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("stdlib")).unwrap();
        std::fs::write(dir.join("stdlib/texto.neb"), "# doc do modulo texto\nclasse Texto\n  estatico funcao dividir usando (s: texto, sep: texto) -> lista => dividir(s, sep)\nfim\n").unwrap();
        std::fs::write(dir.join("stdlib/matematica.neb"), "classe Matematica\nfim\n").unwrap();
        std::fs::write(dir.join("main.neb"), "importar \n").unwrap();
        let _env_guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("NEB_STDLIB");
        std::env::set_var("NEB_STDLIB", dir.join("stdlib"));
        let uri_of = |p: &std::path::Path| format!("file:///{}", p.display().to_string().replace('\\', "/"));
        let main_uri = uri_of(&dir.join("main.neb"));
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"nebula","version":1,"text":"importar \n"}}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":main_uri},"position":{"line":0,"character":9}}}), &mut out);
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        let r = find_resp(&out, 2);
        let labels: Vec<String> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect();
        assert!(labels.iter().any(|s| s == "texto") && labels.iter().any(|s| s == "matematica"), "modulos disponiveis ausentes: {:?}", labels);
        // nomes exportados apos `de texto`
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":main_uri,"version":2},"contentChanges":[{"text":"importar Texto de texto\n"}]}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":main_uri},"position":{"line":0,"character":24}}}), &mut out);
        let r = find_resp(&out, 3);
        let labels: Vec<String> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect();
        assert!(labels.iter().any(|s| s == "Texto"), "exportados ausentes: {:?}", labels);
        match prev { Some(v) => std::env::set_var("NEB_STDLIB", v), None => std::env::remove_var("NEB_STDLIB") }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_completion_inverted_form() {
        // Forma invertida `de <modulo> importar <nomes>`: antes do `importar`
        // oferece módulos; depois, só os exports do módulo já digitado
        // (módulo primeiro, nomes depois — o ponto da sintaxe nova).
        let dir = std::env::temp_dir().join(format!("neb_lsp_impinv_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("stdlib")).unwrap();
        std::fs::write(dir.join("stdlib/texto.neb"), "classe Texto\n  estatico funcao dividir usando (s: texto, sep: texto) -> lista => dividir(s, sep)\nfim\n").unwrap();
        std::fs::write(dir.join("stdlib/matematica.neb"), "classe Matematica\nfim\n").unwrap();
        std::fs::write(dir.join("main.neb"), "de \n").unwrap();
        let _env_guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("NEB_STDLIB");
        std::env::set_var("NEB_STDLIB", dir.join("stdlib"));
        let uri_of = |p: &std::path::Path| format!("file:///{}", p.display().to_string().replace('\\', "/"));
        let main_uri = uri_of(&dir.join("main.neb"));
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        let labels_of = |r: &Value| -> Vec<String> {
            r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect()
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"nebula","version":1,"text":"de \n"}}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":main_uri},"position":{"line":0,"character":3}}}), &mut out);
        let labels = labels_of(&find_resp(&out, 2));
        assert!(labels.iter().any(|s| s == "texto") && labels.iter().any(|s| s == "matematica"), "modulos ausentes apos `de `: {:?}", labels);
        // depois do módulo + `importar`: exports do módulo, não módulos
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":main_uri,"version":2},"contentChanges":[{"text":"de texto importar \n"}]}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":main_uri},"position":{"line":0,"character":18}}}), &mut out);
        let labels = labels_of(&find_resp(&out, 3));
        assert!(labels.iter().any(|s| s == "Texto"), "exports ausentes apos `importar`: {:?}", labels);
        assert!(!labels.iter().any(|s| s == "matematica"), "modulos vazaram para nomes: {:?}", labels);
        // métodos de classes do módulo NÃO são exports
        assert!(!labels.iter().any(|s| s == "dividir"), "metodo de classe vazou como export: {:?}", labels);
        match prev { Some(v) => std::env::set_var("NEB_STDLIB", v), None => std::env::remove_var("NEB_STDLIB") }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn member_completion_imported_class() {
        // Regressão (prints do usuário): `Sistema.` após import NOMEADO
        // voltava vazio (o nome importado era usado como chave de módulo),
        // e `rng.` oferecia `construtor`/privados/variáveis locais de
        // métodos como se fossem membros da instância.
        let dir = std::env::temp_dir().join(format!("neb_lsp_member_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("stdlib")).unwrap();
        std::fs::write(dir.join("stdlib/sistema.neb"),
            "classe Sistema\n  construtor(esse, semente: inteiro = 0)\n    declarar tmp = semente\n    esse.__estado = tmp\n  fim\n  estatico funcao argumentos usando () -> lista => argumentos()\n  funcao _privado usando (esse) -> inteiro => 1\n  funcao metodo_real usando (esse, x: inteiro) -> inteiro => x\nfim\n").unwrap();
        let texto = "de sistema importar Sistema\ndeclarar rng = Sistema()\nSistema.\nrng.\n";
        std::fs::write(dir.join("main.neb"), texto).unwrap();
        let _env_guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("NEB_STDLIB");
        std::env::set_var("NEB_STDLIB", dir.join("stdlib"));
        let uri_of = |p: &std::path::Path| format!("file:///{}", p.display().to_string().replace('\\', "/"));
        let main_uri = uri_of(&dir.join("main.neb"));
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        let labels_completion = |server: &mut Server, out: &mut Vec<String>, id: u64, line: u32, ch: u32| -> Vec<String> {
            handle(server, &json!({"jsonrpc":"2.0","id":id,"method":"textDocument/completion","params":{"textDocument":{"uri":main_uri},"position":{"line":line,"character":ch}}}), out);
            let r = find_resp(out, id);
            r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect()
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"nebula","version":1,"text":texto}}}), &mut out);
        let labels = labels_completion(&mut server, &mut out, 2, 2, 8);
        assert!(labels.iter().any(|s| s == "metodo_real") && labels.iter().any(|s| s == "argumentos"), "Sistema. sem membros: {:?}", labels);
        assert!(!labels.iter().any(|s| s == "_privado" || s == "construtor" || s == "tmp" || s == "__estado"), "Sistema. com vazamentos: {:?}", labels);
        let labels = labels_completion(&mut server, &mut out, 3, 3, 4);
        assert!(labels.iter().any(|s| s == "metodo_real"), "rng. sem membros: {:?}", labels);
        assert!(!labels.iter().any(|s| s == "_privado" || s == "construtor" || s == "tmp" || s == "__estado"), "rng. com vazamentos: {:?}", labels);
        match prev { Some(v) => std::env::set_var("NEB_STDLIB", v), None => std::env::remove_var("NEB_STDLIB") }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn member_completion_via_esse_field() {
        // Regressão (print do usuário): `esse.__loads.` numa linha
        // `funcao add(esse) -> nulo => esse.__loads.` listava exports de
        // módulos (colecoes.Pilha...) em vez dos membros de Pilha — o
        // `->` da assinatura disparava contexto-de-tipo e o campo não
        // tinha tipo registrado.
        let dir = std::env::temp_dir().join(format!("neb_lsp_field_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("stdlib")).unwrap();
        std::fs::write(dir.join("stdlib/pilha.neb"),
            "classe Pilha\n  construtor(esse)\n    esse.__itens = []\n  fim\n  funcao empilhar usando (esse, x) -> nulo\n    esse.__itens.colocar(x)\n  fim\n  funcao tamanho usando (esse) -> inteiro => tamanho(esse.__itens)\nfim\n").unwrap();
        let texto = "de pilha importar Pilha\nclasse ProcessManager\n  declarar __loads\n  construtor(esse)\n    esse.__loads = Pilha()\n  fim\n  funcao add(esse) -> nulo => esse.__loads.empilhar(1)\nfim\n";
        std::fs::write(dir.join("main.neb"), texto).unwrap();
        let _env_guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("NEB_STDLIB");
        std::env::set_var("NEB_STDLIB", dir.join("stdlib"));
        let uri_of = |p: &std::path::Path| format!("file:///{}", p.display().to_string().replace('\\', "/"));
        let main_uri = uri_of(&dir.join("main.neb"));
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"nebula","version":1,"text":texto}}}), &mut out);
        // linha 6 (funcao add...): cursor logo após `esse.__loads.` (col 43)
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":main_uri},"position":{"line":6,"character":43}}}), &mut out);
        let mut found: Option<Vec<String>> = None;
        for m in &out {
            let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
            if let Ok(v) = serde_json::from_str::<Value>(body) {
                if v.get("id").and_then(|i| i.as_u64()) == Some(2) {
                    found = Some(v["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect());
                }
            }
        }
        let labels = found.expect("resposta completion");
        assert!(labels.iter().any(|s| s == "empilhar") && labels.iter().any(|s| s == "tamanho"), "membros de Pilha ausentes: {:?}", labels);
        assert!(!labels.iter().any(|s| s == "__itens" || s == "construtor"), "vazamentos em esse.__loads.: {:?}", labels);
        // hover em dois saltos: esse.__loads.empilhar -> método de Pilha
        handle(&mut server, &json!({"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":6,"character":47}}}), &mut out);
        let mut found_hover: Option<String> = None;
        for m in &out {
            let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
            if let Ok(v) = serde_json::from_str::<Value>(body) {
                if v.get("id").and_then(|i| i.as_u64()) == Some(3) {
                    found_hover = v["result"]["contents"]["value"].as_str().map(|s| s.to_string());
                }
            }
        }
        let h = found_hover.expect("hover empilhar");
        assert!(h.contains("empilhar"), "hover esse.__loads.empilhar vazio/errado: {}", h);
        match prev { Some(v) => std::env::set_var("NEB_STDLIB", v), None => std::env::remove_var("NEB_STDLIB") }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn member_completion_via_esse_list_field() {
        // `esse.__reader.` com tipo `lista[Process]?`: o tipo do campo é
        // embutido (não é classe) — completion tem de listar os membros
        // builtin de lista, não vazar exports/genéricos.
        let src = "classe Porta\n  declarar __fila: lista[inteiro]?\n  construtor(esse)\n    esse.__fila = []\n  fim\n  funcao add(esse) -> nulo => esse.__fila.colocar(1)\nfim\n";
        let uri = "file:///C:/teste_campo_lista.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        // linha 5: cursor logo após `esse.__fila.` (coluna 42)
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":5,"character":42}}}), &mut out);
        let r = find_resp(&out, 2);
        let labels: Vec<String> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect();
        assert!(labels.iter().any(|s| s == "colocar") && labels.iter().any(|s| s == "contem"), "membros de lista ausentes: {:?}", labels);
        // hover em dois saltos para tipo embutido
        handle(&mut server, &json!({"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":5,"character":46}}}), &mut out);
        let r = find_resp(&out, 3);
        let h = r["result"]["contents"]["value"].as_str().unwrap_or("");
        assert!(h.contains("colocar"), "hover esse.__fila.colocar vazio/errado: {}", h);
    }

    #[test]
    fn completion_empty_extende_and_return_type() {
        // Sem nada escrito: `extende <cursor>` e `-> <cursor>` têm de
        // oferecer as classes visíveis (locais inclusas) — antes o
        // escopo imediato (classe/função) não tinha classe nenhuma e
        // voltava vazio/só primitivos.
        let src = "classe Porta\n  funcao add() -> \n  fim\nfim\nclasse Filha extende \nfim\n";
        let uri = "file:///C:/teste_vazio.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        let labels_completion = |server: &mut Server, out: &mut Vec<String>, id: u64, line: u32, ch: u32| -> Vec<String> {
            handle(server, &json!({"jsonrpc":"2.0","id":id,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":line,"character":ch}}}), out);
            let r = find_resp(out, id);
            r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect()
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        // linha 1: `  funcao add() -> ` — cursor no fim (retorno vazio)
        let labels = labels_completion(&mut server, &mut out, 2, 1, 18);
        assert!(labels.iter().any(|s| s == "Porta") && labels.iter().any(|s| s == "inteiro"), "retorno vazio sem tipos/classe local: {:?}", labels);
        // linha 4: `classe Filha extende ` — cursor no fim (pai vazio)
        let labels = labels_completion(&mut server, &mut out, 3, 4, 21);
        assert!(labels.iter().any(|s| s == "Porta"), "extende vazio sem classe local: {:?}", labels);
    }

    #[test]
    fn completion_for_each_element_type() {
        // Regressão (print do usuário): `se prc.` dentro de
        // `para cada prc em reader` (reader: lista[Process]) listava
        // globais em vez dos membros de Process — a variável do laço não
        // tinha tipo e a extração da cadeia engolia o `se ` anterior.
        let src = "classe Process\n  funcao id(esse) -> inteiro => 1\nfim\nfuncao __better_reader(id: numero, reader: lista[Process])\n  para cada prc em reader faca\n    se prc.\n  fim\nfim\n";
        let uri = "file:///C:/teste_foreach.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        // linha 5: `    se prc.` — cursor no fim (depois do ponto, col 11)
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":5,"character":11}}}), &mut out);
        let r = find_resp(&out, 2);
        let labels: Vec<String> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect();
        assert!(labels.iter().any(|s| s == "id"), "membros de Process ausentes: {:?}", labels);
        assert!(!labels.iter().any(|s| s == "__better_reader"), "globais vazaram no lugar de membros: {:?}", labels);
        // hover sobre a variável do laço mostra o tipo do elemento
        handle(&mut server, &json!({"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":5,"character":9}}}), &mut out);
        let r = find_resp(&out, 3);
        let h = r["result"]["contents"]["value"].as_str().unwrap_or("");
        assert!(h.contains("Process"), "hover prc sem tipo: {}", h);
    }

    #[test]
    fn completion_unpack_element_type() {
        // Regressão (print do usuário): depois de `prc, i = f()` com
        // retorno `tupla[Process, número]?`, `prc.` listava membros
        // genéricos de tudo — faltava inferir o tipo do elemento do
        // desempacotamento (`temp[0]` -> Process).
        let src = "classe Process\n  funcao id(esse) -> inteiro => 1\nfim\nfuncao __better_reader(id: numero) -> tupla[Process, numero]?\n  retornar (nulo, 0)\nfim\nfuncao status(id: numero)\n  prc, i = __better_reader(id)\n  prc.\nfim\n";
        let uri = "file:///C:/teste_unpack.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        // linha 8: `  prc.` — cursor no fim (col 6)
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":8,"character":6}}}), &mut out);
        let r = find_resp(&out, 2);
        let labels: Vec<String> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect();
        assert!(labels.iter().any(|s| s == "id"), "membros de Process ausentes: {:?}", labels);
        assert!(!labels.iter().any(|s| s == "__better_reader" || s == "apagar"), "genéricos vazaram: {:?}", labels);
        // hover sobre prc mostra o tipo do elemento desempacotado
        handle(&mut server, &json!({"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":8,"character":4}}}), &mut out);
        let r = find_resp(&out, 3);
        let h = r["result"]["contents"]["value"].as_str().unwrap_or("");
        assert!(h.contains("Process"), "hover prc sem tipo: {}", h);
    }

    #[test]
    fn completion_for_each_over_esse_field() {
        // Regressão (print do usuário): `para cada file em esse.__rd`
        // com __rd: lista[Caminho]? — file. mostrava membros genéricos
        // em vez dos de Caminho (elemento não inferia de membro `esse.`).
        let src = "classe Caminho\n  funcao ler(esse) -> texto => \"x\"\nfim\nclasse Stream\n  declarar __rd: lista[Caminho]?\n  construtor(esse)\n    esse.__rd = []\n  fim\n  funcao proceed_reading(esse)\n    para cada file em esse.__rd faca\n      file.\n    fim\n  fim\nfim\n";
        let uri = "file:///C:/teste_foreach_campo.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        // linha 10: `      file.` — cursor no fim (col 11)
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":10,"character":11}}}), &mut out);
        let r = find_resp(&out, 2);
        let labels: Vec<String> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect();
        assert!(labels.iter().any(|s| s == "ler"), "membros de Caminho ausentes: {:?}", labels);
        assert!(!labels.iter().any(|s| s == "apagar"), "genéricos vazaram: {:?}", labels);
        handle(&mut server, &json!({"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":10,"character":8}}}), &mut out);
        let r = find_resp(&out, 3);
        let h = r["result"]["contents"]["value"].as_str().unwrap_or("");
        assert!(h.contains("Caminho"), "hover file sem tipo: {}", h);
    }

    #[test]
    fn completion_after_call_returning_texto() {
        // Regressão (print do usuário): `f.ler().` (retorno texto) listava
        // membros genéricos de lista/dicionário/texto — a resolução da
        // cadeia exigia CLASSE para o tipo final e desistia em `texto`.
        let src = "classe Arquivo\n  funcao ler(esse) -> texto => \"x\"\nfim\nfuncao f()\n  declarar arq = Arquivo()\n  arq.ler().\nfim\n";
        let uri = "file:///C:/teste_cadeia_texto.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        // linha 5: `  arq.ler().` — cursor DEPOIS do ponto final (col 12)
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":5,"character":12}}}), &mut out);
        let r = find_resp(&out, 2);
        let labels: Vec<String> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect();
        assert!(labels.iter().any(|s| s == "maiusculo") && labels.iter().any(|s| s == "limpar"), "membros de texto ausentes: {:?}", labels);
        assert!(!labels.iter().any(|s| s == "colocar" || s == "apagar"), "membros de lista/dict vazaram: {:?}", labels);
    }

    #[test]
    fn hover_class_shows_ctor_and_call_shows_constructor() {
        // Hover na CLASSE: infos da classe (doc, construtor, métodos).
        // Hover em `Classe(`: infos do CONSTRUTOR (assinatura + doc dele).
        let src = "# Uma pessoa.\nclasse Pessoa\n  # Constrói a pessoa com o nome dado.\n  construtor(esse, nome: texto)\n    esse.nome = nome\n  fim\n  funcao falar_valor usando (esse) -> texto\n    retornar esse.nome\n  fim\nfim\ndeclarar p = Pessoa(\"Ana\")\nfalar(Pessoa)\n";
        let uri = "file:///C:/teste_hover_classe.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} nao encontrada", id);
        };
        let hover_at = |server: &mut Server, out: &mut Vec<String>, id: u64, line: u32, ch: u32| -> String {
            handle(server, &json!({"jsonrpc":"2.0","id":id,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":line,"character":ch}}}), out);
            let r = find_resp(out, id);
            r["result"]["contents"]["value"].as_str().unwrap_or("").to_string()
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        // linha 10: declarar p = Pessoa("Ana") — Pessoa começa na coluna 13
        let h = hover_at(&mut server, &mut out, 2, 10, 15);
        assert!(h.contains("construtor(nome: texto"), "hover chamada sem construtor: {}", h);
        assert!(h.contains("Constrói a pessoa com o nome dado."), "hover chamada sem doc do construtor: {}", h);
        assert!(!h.contains("classe Pessoa"), "hover chamada vazou a classe: {}", h);
        // linha 11: falar(Pessoa) — uso da classe sem chamada
        let h = hover_at(&mut server, &mut out, 3, 11, 8);
        assert!(h.contains("classe Pessoa"), "hover classe sem cabeca: {}", h);
        assert!(h.contains("Uma pessoa."), "hover classe sem doc: {}", h);
        assert!(h.contains("Construtor: `construtor(nome: texto)`"), "hover classe sem assinatura do construtor: {}", h);
        assert!(h.contains("falar_valor"), "hover classe sem metodos: {}", h);
    }

    #[test]
    fn hover_builtin_shows_signature() {
        let uri = "file:///C:/teste_hover.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":"ler_arquivo(\"x\")\nfalar(1)\n"}}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":0,"character":3}}}), &mut out);
        let body = out.iter().filter_map(|m| Some(m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str()))).find(|b| b.contains("\"id\":2")).unwrap();
        assert!(body.contains("ler_arquivo(caminho)"), "hover sem assinatura: {}", body);
        assert!(body.contains("Erro de Arquivo"), "hover sem doc: {}", body);
    }

    #[test]
    fn hover_shows_docstring_and_default_value() {
        // Docstring por comentário acima da definição + valor padrão real
        // na assinatura (não só "= …").
        let src = "# Soma dois números com um deslocamento opcional.\nfuncao somar(using_a, deslocamento = 10)\n  retornar using_a + deslocamento\nfim\nsomar(1)\n";
        let src = src.replace("using_a", "a");
        let uri = "file:///C:/teste_doc.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        // hover na chamada (linha 4, "somar")
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":4,"character":2}}}), &mut out);
        let body = out.iter().filter_map(|m| Some(m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str()))).find(|b| b.contains("\"id\":2")).unwrap_or("");
        assert!(body.contains("deslocamento = 10"), "hover sem default real: {}", body);
        assert!(body.contains("deslocamento opcional"), "hover sem docstring: {}", body);
    }

    #[test]
    fn member_completion_after_call_and_typed_param() {
        // Regressões: (1) `duracao.` com parâmetro anotado não pode cair no
        // contexto de tipo; (2) `Instante.agora().d` resolve pela cadeia de
        // chamadas (retorno inferido de `agora`), oferecendo data_hora().
        let src = "classe Duracao\n  funcao millis usando (esse) => 0\nfim\nclasse Instante\n  estatico funcao agora usando () => Instante(agora_millis())\n  funcao data_hora usando (esse) => 0\nfim\nclasse Tempo\n  estatico funcao dormir usando (duracao: Duracao) => duracao.\n  estatico funcao teste usando ()\n    declarar x = Instante.agora().d\n  fim\nfim\n";
        let uri = "file:///C:/teste_cadeia.neb";
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| server.handle(v, &mut |m| out.push(m));
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"nebula","version":1,"text":src}}}), &mut out);
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} não encontrada", id);
        };
        let pos_of = |needle: &str| -> (usize, usize) {
            let idx = src.find(needle).expect("needle");
            let upto = &src[..idx];
            let line = upto.matches('\n').count();
            let last_nl = upto.rfind('\n').map(|i| i + 1).unwrap_or(0);
            (line, upto[last_nl..].chars().count() + needle.chars().count())
        };
        let labels = |out: &[String], id: u64| -> Vec<String> {
            let r = find_resp(out, id);
            r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect()
        };
        let (l1, c1) = pos_of("duracao.");
        handle(&mut server, &json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":l1,"character":c1}}}), &mut out);
        let got = labels(&out, 2);
        assert!(got.iter().any(|s| s == "millis"), "completion duracao. sem millis: {:?}", got);
        let (l2, c2) = pos_of("Instante.agora().d");
        handle(&mut server, &json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":l2,"character":c2}}}), &mut out);
        let got = labels(&out, 3);
        assert!(got.iter().any(|s| s == "data_hora"), "completion Instante.agora().d sem data_hora: {:?}", got);
    }

    #[test]
    fn imported_class_instance_hover_e_completion() {
        // Regressão: instâncias de classe importada criadas por atribuição
        // simples (`ana = Pessoa(...)`) não tinham símbolo (hover/completion
        // vazios) e `declarar x = Pessoa(...)` não inferia o tipo.
        let dir = std::env::temp_dir().join(format!("neb_lsp_imp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bank = "classe Pessoa\n  declarar nome = \"\"\n  declarar saldo = 0\n  funcao criarConta usando (esse)\n    retornar verdadeiro\n  fim\n  funcao depositar usando (esse, v)\n    esse.saldo = esse.saldo + v\n  fim\nfim\n";
        let main = "importar Pessoa de bank\nfuncao principal usando ()\n  ana = Pessoa(\"Ana\", 19)\n  ana.depositar(1000)\n  declarar balanco = ana.saldo\n  retornar 0\nfim\n";
        std::fs::write(dir.join("bank.neb"), bank).unwrap();
        std::fs::write(dir.join("main.neb"), main).unwrap();
        let uri_of = |f: &std::path::Path| format!("file:///{}", f.display().to_string().replace('\\', "/"));
        let bank_uri = uri_of(&dir.join("bank.neb"));
        let main_uri = uri_of(&dir.join("main.neb"));
        let pos_of = |text: &str, needle: &str, off: usize| -> (usize, usize) {
            let idx = text.find(needle).expect("needle");
            let upto: String = text[..idx].chars().collect();
            let line = upto.matches('\n').count();
            let last_nl = upto.rfind('\n').map(|i| i + 1).unwrap_or(0);
            let col = upto[last_nl..].chars().count() + off;
            (line, col)
        };
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        let mut handle = |server: &mut Server, v: &Value, out: &mut Vec<String>| {
            server.handle(v, &mut |m| out.push(m));
        };
        handle(&mut server, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"initialized","params":{}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":bank_uri,"languageId":"nebula","version":1,"text":bank}}}), &mut out);
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"nebula","version":1,"text":main}}}), &mut out);
        let find_resp = |out: &[String], id: u64| -> Value {
            for m in out {
                let body = m.split("\r\n\r\n").nth(1).unwrap_or(m.as_str());
                if let Ok(v) = serde_json::from_str::<Value>(body) {
                    if v.get("id").and_then(|i| i.as_u64()) == Some(id) { return v; }
                }
            }
            panic!("resposta {} não encontrada em {:?}", id, out);
        };
        let hover_on = |server: &mut Server, out: &mut Vec<String>, id: u64, text: &str, needle: &str, off: usize| -> String {
            let (line, ch) = pos_of(text, needle, off);
            handle(server, &json!({"jsonrpc":"2.0","id":id,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":line,"character":ch}}}), out);
            let r = find_resp(out, id);
            r["result"]["contents"]["value"].as_str().unwrap_or("").to_string()
        };
        // variável criada por atribuição: hover mostra o tipo importado
        let h = hover_on(&mut server, &mut out, 2, main, "ana = Pessoa", 1);
        assert!(h.contains("Pessoa"), "hover ana: {}", h);
        // membro (método) de instância importada
        let h = hover_on(&mut server, &mut out, 3, main, "ana.depositar", 6);
        assert!(h.contains("depositar"), "hover depositar: {}", h);
        // membro (atributo) de instância importada
        let h = hover_on(&mut server, &mut out, 4, main, "ana.saldo", 6);
        assert!(h.contains("saldo"), "hover saldo: {}", h);
        // nome importado: hover mostra a classe, não o símbolo de import
        let h = hover_on(&mut server, &mut out, 5, main, "importar Pessoa", 11);
        assert!(h.contains("classe Pessoa"), "hover Pessoa: {}", h);

        // completion: locais incluem `ana`; `ana.` lista métodos da classe importada
        let (ll, lc) = pos_of(main, "retornar", 2);
        handle(&mut server, &json!({"jsonrpc":"2.0","id":6,"method":"textDocument/completion","params":{"textDocument":{"uri":main_uri},"position":{"line":ll,"character":lc}}}), &mut out);
        let r = find_resp(&out, 6);
        let labels: Vec<&str> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"ana"), "completion locais sem ana: {:?}", labels);

        let main2 = main.replace("  retornar 0\n", "  ana.\n  retornar 0\n");
        handle(&mut server, &json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":main_uri,"version":2},"contentChanges":[{"text":main2}]}}), &mut out);
        let (dl, dc) = pos_of(&main2, "ana.\n", 4);
        handle(&mut server, &json!({"jsonrpc":"2.0","id":7,"method":"textDocument/completion","params":{"textDocument":{"uri":main_uri},"position":{"line":dl,"character":dc}}}), &mut out);
        let r = find_resp(&out, 7);
        let labels: Vec<&str> = r["result"]["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"depositar") && labels.contains(&"criarConta"), "completion ana. sem métodos: {:?}", labels);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_before_initialize() {
        let mut server = Server::new();
        let mut out: Vec<String> = Vec::new();
        server.handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "textDocument/hover", "params": {}}), &mut |m| out.push(m));
        assert!(out[0].contains("-32002"), "{}", out[0]);
    }
}
