# LSP — STATUS

- **Sub-estágio atual:** Stage 9 concluído (9.0–9.9). Próximo: Stage 10
  (stdlib) quando as instruções forem confirmadas / iniciadas.
- **Branch:** `nebforge`

## Feito

- Auditoria pyneb (lsp.py/linter.py/completion.py/typesystem.py/
  LSP_DESIGN.md) × rustneb (lexer/parser/AST/resolver/check/fmt).
- Constatação: AST do rustneb tem só posição de início (sem fim);
  ranges serão derivados (Pos + comprimento do lexema).
- Pasta `VSNeb/vsneb` (extensão 1.5.0 do usuário): só gramática,
  ícones e tema — sem cliente LSP. Base visual reaproveitável em 9.7.

## Feito (resumo)

- 9.1 recovery no parser (AST parcial + NEB001 múltiplos; válidos
  inalterados 122/122; fuzz 1200 sem hangs).
- 9.2 crate `nebanalysis` (escopos/símbolos/outline/refs/overlay/.neblint).
- 9.3 linter 28 códigos + `neb check` (códigos/JSON/exit codes);
  diferencial vs pyneb 21/26 exatos (resto documentado).
- 9.4 `neb lsp` (transporte/lifecycle/diagnósticos).
- 9.5 paridade: documentSymbol/hover/definition/completion/codeAction.
- 9.6 além: references, rename, signatureHelp, formatting (mesmo
  código do `neb fmt`), semanticTokens, highlight, folding, workspace symbols.
- 9.7 extensão VS Code (cliente `neb lsp`, gramática gerada da tabela
  do lexer com drift test, `.vsix` empacotado; run em VS Code real
  **não** executado aqui — checklist manual no README da extensão).
- 9.8 docs de editores (Neovim/Helix/Sublime; removidos na limpeza de
  `docs/` de 2026-12-08, histórico do git) + `neb_installer.iss`.
- 9.9 checklist de mudança de linguagem (idem) + CI com drift/bootstrap.

## Próximo

1. **9.1**: recuperação de erros no parser (AST parcial + múltiplos
   diagnósticos), fuzz 1.000+ mutações, AST de programas válidos
   inalterada (dump-ast).
2. **9.2**: crate `nebanalysis` (escopos/símbolos/índice/overlay).
3. **9.3**: linter (NEB1xx→5xx) + `neb check` com códigos/JSON.
4. **9.4**: `neb lsp` (transporte + lifecycle + diagnósticos).
5. **9.5**: paridade de features (outline/hover/def/completion/codeAction).
6. **9.6**: além do pyneb (rename/references, signatureHelp, fmt,
   semanticTokens etc.).
7. **9.7**: extensão VS Code (base `VSNeb` + cliente `neb lsp`).
8. **9.8**: Neovim/Helix/Sublime + instalador Windows.
9. **9.9**: checklist de mudança de linguagem + CI anti-drift.

## Questões abertas

- NEB402 **decidido (2026-12-08)**: aposentado. O runtime injeta `esse`
  via bind em todo método, então não exigi-lo como 1º parâmetro era erro
  falso (NEB402 + NEB101) num programa válido. Linter registra o `esse`
  implícito no escopo do método.
- Tipos `tupla`/`mesa`/uniões do pyneb não existem no rustneb:
  adaptar NEB301–306 (diferenças intencionais comentadas no `lint.rs`).

## Bugs/limitações conhecidos

- Sem recovery, programas inválidos não geram AST (bloqueia LSP) — 9.1.
- `neb check` para no primeiro erro de sintaxe — 9.1/9.3.
