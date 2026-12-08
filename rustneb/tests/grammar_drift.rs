//! Drift test (Stage 9.7): a gramática TextMate deve mencionar
//! exatamente as palavras-chave do lexer — falha se divergir.

use std::collections::HashSet;
use std::path::Path;

#[test]
fn grammar_covers_lexer_keywords() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lexer_src = std::fs::read_to_string(root.join("nebrt/src/lexer.rs")).expect("lexer.rs");
    let start = lexer_src.find("fn keyword").expect("keyword fn");
    let end = lexer_src[start..].find("matches!").expect("matches");
    let block = &lexer_src[start + end..start + end + 2000];
    let mut keywords: HashSet<String> = HashSet::new();
    let mut rest = block;
    while let Some(i) = rest.find('"') {
        let after = &rest[i + 1..];
        if let Some(j) = after.find('"') {
            keywords.insert(after[..j].to_string());
            rest = &after[j + 1..];
        } else { break; }
    }
    assert!(!keywords.is_empty(), "nenhuma keyword extraída");

    let grammar_path = root.join("vscode-nebula/syntaxes/nebula.tmLanguage.json");
    let grammar = std::fs::read_to_string(&grammar_path).expect("grammar");
    // palavras da seção gerada: tudo após a definição no repository.
    // O include no topo cita o nome; a definição vem depois como chave.
    let gen_start = grammar.rfind("\"keywords-generated\":").expect("definição gerada");
    let generated = &grammar[gen_start..];

    for kw in &keywords {
        assert!(generated.contains(&format!("({})", kw)) || generated.contains(kw),
            "keyword `{}` do lexer não está na gramática gerada", kw);
    }
    // nenhuma palavra dos padrões gerados fora do lexer:
    // só olhar dentro dos "(...)" dos campos "match" gerados.
    let mut rest = generated;
    while let Some(mi) = rest.find("\"match\"") {
        let after = &rest[mi..];
        // grupo real: abre após o lookbehind `(?<![\wÀ-ÿ])(`
        let Some(rel) = after.find("])(") else { break };
        let open = rel + 2;
        let after_open = &after[open + 1..];
        let Some(close) = after_open.find(')') else { break };
        let group = &after_open[..close];
        for token in group.split('|') {
            let t = token.trim();
            if t.is_empty() { continue; }
            assert!(keywords.contains(t),
                "gramática menciona `{}` que não é keyword do lexer", t);
        }
        rest = &after_open[close..];
        if rest.len() < 10 { break; }
    }
}

fn keyword_like(t: &str) -> bool {
    // heurística: só minúsculas/acentos, sem dígitos no início
    !t.is_empty() && t.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false)
        && t.chars().all(|c| c.is_alphabetic())
}
