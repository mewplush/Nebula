# TL;DR — biblioteca padrão (Stage 10)

Estado em 2026-12-08. Auditoria completa: `../docs/STDLIB_AUDIT.md`.
Regras de estilo: `../docs/STYLE.md`. Desenho nativo: `../docs/NATIVE_MODULES.md`.
Concorrência: `../docs/CONCURRENCY.md`.

- **Sub-estágio atual:** 10.1 em andamento — desenho aprovado em 2026-12-08
  (com a nota do autor no `STYLE.md` §10: bibliotecas como classes
  utilitárias, métodos estáticos, núcleo em Nebula quando der).
- **Existe** `stdlib/` com código: `texto.neb` (classe `Texto`). O restante
  da superfície atual continua sendo os nativos em `nebrt/src/builtins.rs`
  + membros em `nebrt/src/ops.rs` (63 nomes globais; ver auditoria §1),
  que viram núcleo/compatibilidade sob as classes.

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

- Stage 10.0: `docs/STDLIB_AUDIT.md` (inventário rustneb × pyneb, lacunas
  por tier), `docs/STYLE.md`, `docs/NATIVE_MODULES.md`,
  `docs/CONCURRENCY.md`, este `STATUS.md`.
- Baseline prévia: suíte completa verde em 2026-12-08 (antes dos docs) e
  bootstrap S2 == S3 verificado no Stage 9; re-verificação na entrega do 10.0.
- Métodos estáticos por convenção (sem `esse` = estático, chamado na
  classe) nos três motores + nebforge (`vm.neb`); ver `STYLE.md` §10.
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

## Próximo trabalho

1. 10.1 continua: `colecoes` (com a versão completa do esboço
   `docs/valores.neb`: `Mesa`/opcionais como classes — Q4 decide-se lá),
   depois `erros`, `bytes`. Uma por vez, com golden nos três motores.
2. Infraestrutura adiada (não bloqueia Nebula): registro único de specs
   (`NativeSpec`) do desenho nativo — vira pré-requisito dos módulos
   nativos do Tier 2/3. Q1–Q8 seguem como registro; as decisões tomadas
   até aqui estão anotadas junto de cada uma.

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
  existem. Tudo inventariado na auditoria §1.2 — padronizar é trabalho do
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
  hoje (ver `CONCURRENCY.md`).
- Código em Nebula da stdlib precisa passar pelo nebforge (S2 == S3):
  nada de recurso só-interpretador nos arquivos de `stdlib/`.
- Footgun de ambiente: um `neb.exe` antigo (pré-LSP) na raiz de `rustneb/`
  pode mascarar o `neb` do PATH — não é bug do repositório, é resíduo local.
