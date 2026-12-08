# Stage 9.0 — matriz de paridade (pyneb × rustneb)

Auditoria em 2026-12-08. Fonte: `pyneb/src/nebula/lsp.py` (450 linhas),
`linter.py` (1355), `completion.py` (364), `typesystem.py`,
`LSP_DESIGN.md`, `vscode-nebula/`; rustneb: `lexer.rs`, `parser.rs`,
`ast.rs`, `resolver.rs`, `check`/`fmt` em `lib.rs`/`main.rs`.

## Decisões propostas (aguardando aprovação do usuário)

- **(a) Onde vive o servidor:** Rust dentro de `neb` como `neb lsp`,
  núcleo de análise em crate própria `nebanalysis` (para o nebforge
  espelhar depois). Alternativas rejeitadas: Nebula puro (precisa de
  JSON + loop stdio + velocidade — prematuro) e manter o Python
  (viola "sem ferramentas externas").
- **(b) Códigos NEB e textos:** manter códigos e mensagens idênticos
  ao pyneb quando a regra for a mesma, para `.neblint` existentes
  continuarem valendo. Diferenças intencionais em `LSP_DIFFERENCES.md`.
- **(c) Modelo de diagnóstico:** `{code, severity (erro/aviso/dica),
  message, range (linha/col 1-based, code points), end (linha/col),
  related, fixes[], meta}`. UTF-16 só na fronteira do protocolo.
- **(d) Quirks do interpretador:** não copiar cegamente; para cada um,
  verificar o rustneb e registrar em `LSP_DIFFERENCES.md`.
- **(e) Extensão:** nome `vsneb` (a pasta `VSNeb` do usuário traz a
  extensão 1.5.0 publicada, só gramática/ícones/tema — sem cliente
  LSP). Migração: `nebula.serverCommand` → continua aceito como
  legado; novo padrão `nebula.serverCommand` default `neb`, args
  `["lsp"]`. A extensão antiga do pyneb (`vscode-nebula` 0.2.0) é a
  base do cliente.

## Posições na AST do rustneb (verificado)

- Cada nó carrega **um** `Pos` (início, 1-based). **Não há posição de
  fim.** Diagnósticos com range precisam de tamanhos derivados
  (nome de variável/membro/classe a partir do texto-fonte ou do nó).
- Tokens têm `pos_start`/`pos_end` (lexer), mas a AST descarta o fim.
- Plano: `nebanalysis` computa ranges a partir de (Pos, comprimento
  do nome/lexema), sem mudar a AST (evita tocar lexer/parser/IR).

## Paridade: códigos do linter (28)

| Código | Severidade (pyneb) | rustneb hoje | Esforço | Nota |
|---|---|---|---|---|
| NEB001 erro de sintaxe | erro | parcial: `neb check` para no 1º erro, sem recuperação | alto (9.1) | precisa de recovery |
| NEB101 nome não declarado | erro | parcial: resolver dá Erro de Nome + sugestão | médio | virar código; kinds: var local vs import |
| NEB102 atribuição a constante | erro | feito pelo resolver? (verificar) | baixo | `constante` + assign |
| NEB104 nome inexistente/privado no módulo | erro | parcial (VM dá erro em runtime) | médio | exige análise cross-file |
| NEB105 módulo não encontrado | erro | parcial (runtime) | médio | idem |
| NEB106 módulo sem o membro | erro | parcial (runtime) | médio | idem |
| NEB107 módulo com erro de sintaxe | aviso | ausente | médio | análise limitada |
| NEB201 código inalcançável | aviso | **feito** (resolver, sem código) | baixo | só renomear p/ código |
| NEB202 variável/função local nunca usada | aviso | **feito** (resolver) | baixo | idem |
| NEB203 parâmetro nunca usado | dica | parcial (mesmo aviso de NEB202 hoje) | baixo | separar param de local |
| NEB204 importação nunca usada | aviso | ausente | médio | rastrear uso de imports |
| NEB205 definição duplicada | aviso | parcial: resolver dá **erro** de sintaxe | baixo | rebaixar p/ aviso? decidir |
| NEB206 sombreia função nativa | dica | ausente | baixo | comparar com BUILTIN_NAMES |
| NEB207 variável criada por atribuição | dica | ausente | médio | assign sem declare prévio |
| NEB209 atribuição em função cria local | aviso | ausente | médio | escopo de função × global |
| NEB210 declarar em método cria esse.x | dica | ausente | baixo | contexto de método |
| NEB301 tipo desconhecido/inválido | erro | ausente | médio | tiposystem.py é a spec |
| NEB302 valor incompatível c/ tipo | erro | parcial: resolver avisa só literais | médio | estender p/ inferência |
| NEB303 nº de argumentos | erro | parcial (runtime) | médio | aridade de funções conhecidas |
| NEB304 argumento incompatível c/ tipo | erro | ausente | médio | tipos anotados |
| NEB305 retorno incompatível | erro | parcial (literais, via resolver) | médio | idem NEB302 |
| NEB306 retorno pode não retornar | aviso | ausente | baixo | fluxo simples |
| NEB401 uso inválido de super | erro | parcial (runtime) | baixo | contexto de método/herança |
| NEB402 método sem `esse` 1º param | erro | aposentado (2026-12-08) | — | runtime injeta `esse` via bind; exigir declaração era erro falso |
| NEB403 superclasse inválida | erro | parcial (runtime) | baixo | nome existe? é classe? |
| NEB404 atributo/método inexistente | aviso | ausente | médio | classes conhecidas |
| NEB501 retornar fora de função | erro | ausente | baixo | contexto |
| NEB502 parar/continuar fora de laço | erro | parcial (golden `test_break_outside_loop` é erro em runtime) | baixo | reusar regra do lowering |

Observações:
- NEB103 e NEB208 **não existem** no pyneb (números pulados).
- Tipos do pyneb incluem `tupla`, `mesa` (set) e uniões `ou` — o
  rustneb **não** tem tuplas/sets; uniões `ou` e o açúcar `tipo?`
  (= `tipo ou nulo`) foram adicionados em 2026-12-08 à gramática de
  tipos (`inteiro`, `real`, `texto`, `booleano`, `nulo`, `lista[...]`,
  `dicionário[...]` + nomes de classes). Diferenças em
  `LSP_DIFFERENCES.md`.
- O resolver do rustneb já cobre NEB201/202 (+ sugestões estilo
  NEB101) — reaproveitar.

## Paridade: capacidades LSP

| Recurso | pyneb hoje | rustneb | Esforço |
|---|---|---|---|
| initialize/shutdown/exit | feito | ausente | médio (9.4) |
| didOpen/didChange(full)/didClose/didSave | feito | ausente | médio |
| publishDiagnostics | feito | ausente | baixo (sobre analysis) |
| documentSymbol | feito (outline) | ausente | médio |
| hover (tipo/assinatura/classe) | feito | ausente | médio |
| definition (+ módulos importados) | feito | ausente | médio |
| completion (`.` e demais contextos) | feito | ausente | alto |
| codeAction (quickfix + organizeImports) | feito | ausente | alto |
| rename / references | **aberto** no pyneb | ausente | alto (9.6.1) |
| signatureHelp | aberto | ausente | médio (9.6.2) |
| formatting | aberto (pyneb não tem; rustneb tem `neb fmt`) | parcial (`neb fmt` CLI) | baixo (9.6.3) |
| semanticTokens / highlight / folding / workspaceSymbol | aberto | ausente | médio (9.6.4) |
| inlayHints | aberto | ausente | médio (9.6.5) |
| UTF-16 ↔ code points, emoji, CRLF, BOM | feito+testado | ausente | baixo |
| last-good analysis / blank-line p/ completion | feito | ausente | baixo (fatorar no 9.5 se recovery bastar) |

## Paridade: contextos de completion (pyneb)

| Contexto | pyneb | rustneb |
|---|---|---|
| nomes em escopo (inner→outer) | feito | ausente |
| membros após `esse.`/`super.`/instância/`modulo.` | feito | ausente |
| métodos builtin lista/string/dict | feito | ausente (nomes vêm de `ops.rs`) |
| tipos após `:` `->` `extende` | feito | ausente |
| módulos e nomes após `importar` | feito | ausente |
| keywords + snippets (toda snippet parseia) | feito | ausente |
| nada dentro de string/comentário/nomeando | feito | ausente |

## Paridade: quick fixes (pyneb)

| Fix | pyneb | rustneb |
|---|---|---|
| did-you-mean (nomes/membros/tipos/classes/imports) | feito | ausente (resolver já sugere nomes) |
| remover import não usado / organizeImports | feito | ausente |
| adicionar `esse` | feito | ausente |
| adicionar `declarar` | feito | ausente |
| `declarar x` → `esse.x` em método | feito | ausente |
| renomear não-usado p/ `_x` | feito | ausente |
| remover linha inalcançável | feito | ausente |

## Quirks a verificar (pyneb × rustneb)

- `lista[i] = valor` — pyneb quebrava; rustneb suporta (goldens
  `test_list_literal` etc.). Não portar o quirk.
- `int(3.9)` — pyneb devolvia 3.9; rustneb trunca (Stage prévio).
  Linter deve seguir o rustneb.
- Demais: conferir em `pyneb/CHANGELOG.md` durante 9.3 e registrar.

## Ordem proposta (resumo)

9.1 recovery no parser (semântica de programas válidos intacta) →
9.2 `nebanalysis` → 9.3 linter + `neb check` → 9.4 `neb lsp` →
9.5 features de paridade → 9.6 além → 9.7 extensão (usando a base
`VSNeb/vsneb` + cliente do `vscode-nebula` do pyneb) → 9.8 outros
editores/instalador → 9.9 drift tests/checklist.
