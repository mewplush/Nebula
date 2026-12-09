# TL;DR — biblioteca padrão (Stage 10)

Estado em 2026-12-08. Regras de estilo (normativo): `../docs/DESIGN.md`.
Desenho nativo: `../docs/NATIVE_MODULES.md`. Aprendizado/tutorial:
`../docs/TUTORIAL.md`; builtins: `../docs/BUILTINS.md` (gerado das specs).
Os documentos de auditoria/desenho dos estágios 9–11 foram removidos de
`docs/` na limpeza de 2026-12-08 e vivem no histórico do git.

- **Sub-estágio atual:** **Stage 11 completo** (11.1 `matrizd`, 11.2
  `janela` Win32/opacos, 11.3 `jogo`, projetos finais em `projetos/` na
  branch `projects/aceite`, tipagem completa da stdlib, LSP com cadeias
  de chamadas e specs de nativos). Decisões D1–D8 do desenho do Stage 11
  estão no histórico do git (`docs/STAGE11_DESIGN.md` removido na limpeza).
- `stdlib/` tem 20+ módulos (ver Concluído). Os globais nativos seguem
  como núcleo/compatibilidade sob as classes utilitárias.

## Ordem de tiers (dependência permitida: só do mesmo tier ou inferior)

| Tier | Sub-estágio | Módulos |
|---|---|---|
| 1 | 10.1 | `texto`, `matematica`, `colecoes`, `erros`, `bytes` |
| 2 | 10.2 | `es`, `arquivo`, `caminho`, `diretorio`, `sistema`, `processo`, `tempo`, `aleatorio` |
| 3 | 10.3 | `teste`, `log`, `cli`, `diff`, `bench` |
| 4 | 10.4 | `json`, `toml`, `csv`, `regex`, `url`, `hash`, `compressao`, `serializacao` |

Regra de CI proposta (ainda não implementada): script em `scripts/` que
falha se arquivo de `stdlib/` importar módulo de tier maior que o seu —
padrão espelhando o teste de deriva da gramática do Stage 9.

## Concluído

- Stage 10.0: auditoria rustneb × pyneb, guia de estilo (hoje fundido em
  `docs/DESIGN.md`), `docs/NATIVE_MODULES.md`, análise de concorrência
  (histórico do git), este `STATUS.md`.
- Baseline prévia: suíte completa verde em 2026-12-08 (antes dos docs) e
  bootstrap S2 == S3 verificado no Stage 9; re-verificação na entrega do 10.0.
- Métodos estáticos por convenção (sem `esse` = estático, chamado na
  classe) nos três motores + nebforge (`vm.neb`); ver `docs/DESIGN.md` §1/§7.
- `texto` (10.1): classe `Texto` em `stdlib/texto.neb` sobre os nativos
  existentes + `repetir`/`preencher`/`preencher_esquerda`/`contar` novos.
  Golden `tests/test_stdlib_texto.*` nos três motores.
- Distribuição: `build.rs` copia `stdlib/*.neb` ao lado do executável;
  instalador inclui `stdlib\`; harness de testes usa `NEB_STDLIB`.
- `matematica` (10.1): classe `Matematica` + constantes `PI`/`E` em
  `stdlib/matematica.neb`; trig/log/exp nativos novos em `nebrt`
  (`seno`, `cosseno`, `tangente`, `arco_*`, `logaritmo`, `log10`,
  `exponencial` — listas do LSP/resolver/nebforge atualizadas junto).
  Golden `tests/test_stdlib_matematica.*`.
- **Stage 10 completo (10.1–10.4):** `colecoes`, `valores`, `erros`,
  `bytes`, Tier 2 (`es`, `arquivo`, `caminho`, `diretorio`, `sistema`,
  `processo`, `tempo`, `aleatorio`), Tier 3 (`log`, `cli`, `bench`,
  `diff`) e Tier 4 (`regex` nativo via crate `regex`, `url`, `hash`
  SHA-256/FNV em Nebula, `csv`, `json`, `toml`, `compressao` via
  `flate2`, `serializacao` binária). Erros nomeados via
  `NativeError::Typed` (arquivo/processo). Goldens por módulo nos três
  motores; suíte completa e bootstrap S2==S3 verdes na entrega.

## Próximo trabalho

1. **Stage 11 completo** (branch `projects/aceite`): `matrizd`
   (NumPy-verificado, bench: matmul ~1.8× mais lento que loop manual no
   interpretador — sem crate de álgebra, Gauss-Jordan em Nebula),
   `janela` Win32 (objetos opacos nativos, tag 12; Linux/macOS fora),
   `jogo`, tipagem completa (`-> Tipo` + parâmetros anotados em toda a
   stdlib), LSP com resolução de cadeias de chamadas e retorno inferido,
   e `native_specs()` (assinatura/doc de todos os nativos no hover e no
   completion). Projetos finais em `projetos/`: `fisica2d.neb` (com
   `--teste` determinístico), `pong.neb`, `wordle.neb` (com `--teste`
   via stdin). Demos `snake`/platformer do 11.3 não foram escritos —
   substituídos pelos projetos finais escolhidos pelo autor.
2. **11.4 `gui` entregue** (Rotulo, Botao, EntradaTexto, CaixaSelecao,
   Painel/Linha/Coluna sobre `janela`; golden `test_stdlib_gui.*`).
   Projetos finais compilados em `projetos/builds/` (gitignored):
   `fisica2d.exe`, `pong.exe`, `wordle.exe` (~10,7 MB cada, stub+payload),
   verificados por smoke-test (`--teste` determinístico nos dois
   testáveis; pong vivo sem erros).
3. Restam adiados: objetos opacos para `Bytes`/`Processo` (infra pronta,
   APIs estáveis em Nebula/dict), listas de nomes do LSP geradas do
   registro (resolver/lint ainda à mão, servidor consome `native_specs`),
   som em `jogo`, Linux/macOS da `janela`.

## Questões abertas (bloqueiam o item indicado)

- **Q1** — Predicados novos: `é_*` (pyneb) ou nome seco estilo rustneb?
- **Q2** — Argumentos nomeados: confirmar só posicionais (linguagem não tem).
- **Q3** — Helper de opcional/resultado na lib `erros` ou só tipos nomeados?
- **Q4** — `ordenar` como método muta ou devolve cópia? (diverge do atual)
- **Q5** — `Value::Native` carrega `NativeSpec` no payload ou mapa paralelo?
  (recomendação no desenho: payload)
- **Q6** — Objetos opacos: identidade única (`Rc`) ou cópia por valor?
- **Q7** — Módulo nativo × arquivo local com o mesmo nome: quem vence?
- **Q8** — Concorrência cooperativa pós-10.4 entra no horizonte ou não?

## Bugs conhecidos / gaps (não regressões do Stage 10)

- LSP mantém listas de built-ins triplicadas e sem assinaturas/docs
  (`resolver.rs`, `lint.rs`, `server.rs`) — corrigido pelo desenho
  `NATIVE_MODULES.md §6`, ainda não implementado.
- Métodos inconsistentes hoje: `lista.tamanho` é callable, `texto.tamanho`
  é valor; `mapear`/`filtrar` só existem como caso especial de lowering,
  não como membros; `todos`/`algum`/`reduzir`/`agrupar`/`dict.itens` não
  existem. Tudo inventariado na auditoria do Stage 10.0 (histórico do git) — padronizar é trabalho do
  10.1 (`colecoes`), com testes de compatibilidade.

## Dores de linguagem que limitam a stdlib

- Importar não executa código solto do módulo: só definições + `declarar`
  puros. Módulos da stdlib não podem ter inicialização efeito-colateral
  nem tabelas computadas na carga.
- Sem tupla/conjunto (uniões `a ou b` e `a?` nas anotações já existem);
  erro entregue ao `capturar` é dict de
  5 chaves fixas (`mensagem/tipo/arquivo/linha/coluna`).
- Overflow de `i64` é erro de runtime; `e`/`ou` retornam operandos;
  anotações além de `inteiro` são ignoradas em runtime.
- `Value` todo em `Rc`/`RefCell`: nenhuma API pode prometer thread-safety
  hoje (concorrência é trabalho adiado, sem desenho vigente).
- Código em Nebula da stdlib precisa passar pelo nebforge (S2 == S3):
  nada de recurso só-interpretador nos arquivos de `stdlib/`.
- Footgun de ambiente: um `neb.exe` antigo (pré-LSP) na raiz de `rustneb/`
  pode mascarar o `neb` do PATH — não é bug do repositório, é resíduo local.
