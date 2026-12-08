# nebforge — STATUS

- **Sub-estágio atual:** 8.2 concluído — seguindo p/ 8.3 (autorizado sem
  aprovações intermediárias)
- **Branch:** `nebforge` · último commit 8.2: `9db0520`

## Feito

- Auditoria dos passes do rustneb (tabela em DESIGN.md §1).
- DESIGN.md escrito (layout, representação dicts-com-etiqueta, dumps,
  erros, lacunas G1–G11, plano de velocidade/features F1–F10).
- Medições: corpus de 430 KB — parse+resolve 0,22 s, +lowering/dump 0,33 s
  (release). Scan em Nebula via `s[i]` é quadrático (não terminou) — achado
  que motiva bytes no lexer (F1/F3).
- **8.1**: `ler_bytes`/`escrever_bytes`/`escrever_erro` no rustneb
  (testes `test_bytes_*`, `test_escrever_erro` + captura de stderr,
  bench `bytescan.neb`). Antes: scan via `s[i]` não terminou em minutos;
  depois: ver bench.py.

- **8.2**: `neb dump-ast` no S0 + lexer/parser/astfmt em Nebula
  (`lexer.neb`, `parser.neb`, `astfmt.neb`, driver `dumpast.neb`;
  classes `Token`/`Lexer`/`Parser`, enum `TipoToken`, nós = dicts).
  Diferencial: 121/121 arquivos do corpus byte-idênticos; fuzz de
  1.200 mutações: mesmo aceite/rejeição e mesma posição de erro.
  Tempos (release): maior arquivo (parser.neb, 42 KB) S0 0,30 s vs
  nebforge 2,78 s (~10× mais lento).
- **Corretivos no S0 durante 8.2** (semântica preservada):
  - `enum` visível entre módulos (filtros de módulo no IR e no
    interpretador + pré-declaração no resolver).
  - Correção de bug: interpolações múltiplas `"${a}:${b}:${c}"`
    avaliavam sempre a 1ª variável no VM/nativo (posições do sub-parse
    colidiam na chave `Pos` do resolver). Agora as posições internas
    são deslocadas pela coluna na string. Golden `test_interp_multi`.

## Próximo

1. **8.3**: resolver + lowering em Nebula, dumps de IR idênticos.
4. **8.4**: emissor de bytecode byte-idêntico; decisão sua sobre nativo
   (a/b/c) antes de continuar.
5. **8.5**: driver (`build/run/check/ir/tokens`), VM em Nebula p/ `run`.
6. **8.6**: `scripts/bootstrap.{sh,ps1}`, ponto fixo S2==S3.
7. **8.7**: trusting-trust, seed versionado, BOOTSTRAP.md, CI.

## Questões abertas (aguardando decisão)

- Aprovar F1 (bytes) e F2 (stderr) para 8.1? (únicos bloqueantes)
- G2: workaround com bytes (recomendado) vs. cache de chars em `Value::Str`.
- D1 (8.4): alvo nativo — bytecode+stub vs. emissor à mão vs. plugin C-ABI.
  Não decidir antes de 8.4, conforme o roteiro.
- G3/F6 (spawn): recomendação é **não** fazer; `run` via VM em Nebula (F5).

## Bugs/limitações conhecidos relevantes ao bootstrap

- `s[i]` em string é O(n) por acesso nos 4 engines (G2).
- Limite de recursão 2000 frames em todos os engines (G5).
- `.exe` gerado não foi verificado em máquina limpa (carregado de 8.5).
