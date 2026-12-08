# LSP — STATUS

- **Sub-estágio atual:** 9.0 concluído (matriz em `docs/LSP_PARITY.md`);
  seguindo p/ 9.1 conforme autorização (sem esperar aprovação).
- **Branch:** `nebforge`

## Feito

- Auditoria pyneb (lsp.py/linter.py/completion.py/typesystem.py/
  LSP_DESIGN.md) × rustneb (lexer/parser/AST/resolver/check/fmt).
- Constatação: AST do rustneb tem só posição de início (sem fim);
  ranges serão derivados (Pos + comprimento do lexema).
- Pasta `VSNeb/vsneb` (extensão 1.5.0 do usuário): só gramática,
  ícones e tema — sem cliente LSP. Base visual reaproveitável em 9.7.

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

- NEB402 (método sem `esse` como 1º parâmetro é erro no pyneb; no
  rustneb é aceito): portar como aviso ou manter ausente? Decisão em
  9.3, registrada aqui.
- Tipos `tupla`/`mesa`/uniões do pyneb não existem no rustneb:
  adaptar NEB301–306 (ver `LSP_DIFFERENCES.md` quando implementado).

## Bugs/limitações conhecidos

- Sem recovery, programas inválidos não geram AST (bloqueia LSP) — 9.1.
- `neb check` para no primeiro erro de sintaxe — 9.1/9.3.
