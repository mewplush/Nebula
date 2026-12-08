# Checklist de mudança de linguagem

Toda mudança na linguagem (keyword, sintaxe, builtin, método) deve
atualizar, **nesta ordem**:

1. **Lexer** (`nebrt/src/lexer.rs`): tabela `keyword()` e tokens.
2. **Parser** (`nebrt/src/parser.rs`) e **AST** (`nebrt/src/ast.rs`).
3. **Resolver** (`nebrt/src/resolver.rs`): escopos, slots, capturas,
   avisos; `BUILTIN_NAMES` se houver builtin novo.
4. **Análise** (`nebanalysis`): walker (`walk.rs`), linter (`lint.rs`)
   — códigos NEB novos entram em `RULES` e na matriz de paridade.
5. **Linter/completion** (`nebanalysis::lint`/`server.rs`): contextos
   novos de completion; membros builtin em `server.rs`
   (`LIST_MEMBERS` etc.) devem espelhar `nebrt/src/ops.rs`.
6. **Gramática TextMate** (`vscode-nebula/syntaxes/nebula.tmLanguage.json`):
   regenerar a seção `keywords-generated` a partir da tabela do lexer
   (script `stage9_gen_grammar3.py` ou equivalente) e rodar
   `cargo test --test grammar_drift`.
7. **Snippets** (`vscode-nebula/snippets/nebula.json` e
   `SNIPPETS` em `server.rs`): toda snippet deve parsear
   (`neb check` limpo / dump-ast ok).
8. **Formatador** (`nebrt/src/fmt.rs`): round-trip idempotente +
   comportamento preservado (`stage9_fmtcheck3.py`).
9. **nebforge** (`nebforge/*.neb`): espelhar lexer/parser/resolver/
   lowering quando a mudança afetar o front-end; rodar os
   diferenciais (dump-ast, dump-ir, bytecode, run) e o bootstrap.
10. **Testes**: goldens em `tests/` (4 engines), `cargo test`,
    `scripts/bootstrap.ps1` (ponto fixo), CI verde.

Regra de ouro: **uma fonte de verdade** — lexer (keywords), parser
(sintaxe), resolver (escopos). Gramática, completion e linter são
derivados; drift é detectado por teste, nunca por revisão manual.
