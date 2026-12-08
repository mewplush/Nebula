# TL;DR — biblioteca padrão (Stage 10)

Estado em 2026-12-08. Auditoria completa: `../docs/STDLIB_AUDIT.md`.
Regras de estilo: `../docs/STYLE.md`. Desenho nativo: `../docs/NATIVE_MODULES.md`.
Concorrência: `../docs/CONCURRENCY.md`.

- **Sub-estágio atual:** 10.0 (auditoria + desenhos) — aguardando aprovação
  dos desenhos e das questões Q1–Q8 antes de escrever qualquer biblioteca.
- **Ainda não existe** pasta `stdlib/` com código; a "stdlib" atual são os
  nativos em `nebrt/src/builtins.rs` + membros em `nebrt/src/ops.rs`
  (63 nomes globais; ver auditoria §1).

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

## Próximo trabalho

1. Aprovação de Q1–Q8 (abaixo).
2. Infraestrutura pré-10.1 (decidida no desenho nativo): registro único de
   specs (`NativeSpec`) consumido pelos motores e pelo LSP, fim das listas
   manuais de built-ins. **Não** é biblioteca nova — é pré-requisito.
3. 10.1 uma biblioteca por vez (`texto` primeiro, por ter mais superfície
   já existente), cada uma com API/erros/divisão apresentados e aprovados
   antes da implementação.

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
