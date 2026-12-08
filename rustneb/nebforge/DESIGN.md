# nebforge — design (sub-stage 8.0 audit)

nebforge é o compilador da Nebula escrito em Nebula. Ele compila programas
Nebula para o mesmo formato de bytecode que a VM do rustneb executa
(payload v2), de modo que um `.exe` produzido pelo nebforge roda no mesmo
stub de runtime. O seed (S0) é o binário `neb` do Rust.

## 1. Auditoria do rustneb: passes atuais

| Pass | Arquivo(s) | Linhas | Entrada | Saída | O que precisaria em Nebula |
|---|---|---|---|---|---|
| Lexer | `rustneb/src/lexer.rs` | 178 | fonte (string) | `Vec<Token>` (kind, pos início/fim) | varredura de chars, cursor, palavras-chave, interpolações `${}` viram um token só |
| Parser | `rustneb/src/parser.rs` | 689 | tokens | AST (`Stmt`/`Expr` com `Pos`) | descida recursiva, precedência, consumo de `fim`, lookahead de lambda `(...) =>` |
| Formatador | `rustneb/src/fmt.rs` | 322 | AST | texto | (não é parte do compilador; o dump de AST é outro formato, ver §4) |
| Resolver | `rustneb/src/resolver.rs` | 675 | AST | `Resolution`: mapas pos→slot/captura/global, `FuncInfo` (slots, capturas), avisos | pilhas de escopos, cadeias de captura, Levenshtein p/ sugestões |
| Lowering IR | `src/ir.rs` (parte) | ~900 de 1571 | AST + Resolution | `IRModule{functions, blocks, instrs}` | blocos básicos, registradores, contextos de laço/handler |
| Interpretador IR | `src/ir.rs` (parte) | ~600 | IR | execução | **não** é portado: nebforge só emite bytecode |
| Bytecode | `src/bytecode.rs` | 469 | `Vec<IRModule>` | bytes (`NEBVM1`) | escritor de bytes, ids remapeados por módulo |
| VM | `src/ir.rs` (execução) | ~600 | bytecode decodificado | execução | não portado na primeira versão (ver G8) |
| Nativo | `src/native.rs` | 2619 | IR (todas as instrs) | código de máquina + seção `NEBNTV1` | decisão adiada p/ 8.4 (Cranelift é Rust) |
| Runtime | `nebrt/` (value/ops/builtins/ffi) | ~1900 | — | valores, ops, stdlib, ABI | **não** portado: nebforge emite para este runtime |
| Driver/CLI | `src/main.rs`, `src/lib.rs` | ~935 | argv | arquivos `.exe`, saída | paridade de comandos em 8.5 |

Total do projeto Rust: ~9.900 linhas. O nebforge **não** porta runtime nem
backend nativo na primeira versão: ele porta lexer→parser→resolver→IR→bytecode
(e os dumps de teste), que somam ~2.700 linhas em Rust. Estimativa em Nebula:
2.500–3.500 linhas (sem tipagem, sem enum exaustivo, com dicts verbosos).

## 2. Layout e módulos

```
nebforge/
  DESIGN.md        este arquivo
  STATUS.md        estado vivo do bootstrap
  main.neb         driver CLI (build/run/check/ir/tokens/dump-ast)
  lexer.neb        fonte -> tokens
  parser.neb       tokens -> AST
  astfmt.neb       AST -> texto canônico (dump de teste)
  resolver.neb     AST -> anotações (slots/capturas) + avisos
  ir.neb           AST+anotações -> IR (+ dump textual p/ teste)
  emitir.neb       IR -> bytes do bytecode (formato NEBVM1 + payload v2)
```

Dependências (via `importar X como x`):

- `main` → todos os demais.
- `parser` → `lexer` (só pelas constantes de tipo de token — na prática,
  convenção de dicts compartilhada; sem importação necessária).
- `resolver` → `parser` (convenção de nós). `ir` → `parser`+`resolver`.
  `emitir` → `ir`. `astfmt` → `parser` (só convenção).

Não há tipos compartilhados via import: as convenções abaixo são o contrato.

## 3. Representação de dados: dicts com etiqueta (decisão)

**Decisão: nós como dicionários com campo `t` (etiqueta string) + campos.**
Ex.: `{t: "bin", op: "+", esq: ..., dir: ..., l: 3, c: 9, id: 41}`.

Justificativa frente a classes:

- A AST tem ~35 formas de nó; classes exigiriam ~35 classes + construtores
  e métodos de acesso verbosos, sem ganho (Nebula é dinâmico, sem checagem).
- Dicts têm sintaxe curta, acesso `no.campo`, e são o formato natural para
  mapas do resolver (chave = `id` inteiro do nó, hashable).
- O custo é não ter exaustividade: campo faltando vira
  `Chave 'x' não encontrada` em tempo de execução do nebforge — aceitável
  para um compilador interno, e os testes diferenciais pegam regressões.

Tokens são **listas** `[kind, valor, linha, coluna]` (kind inteiro, constantes
exportadas do lexer): acesso posicional O(1) no hot loop do parser, sem hash
por token. Nós de AST/IR são dicts (legibilidade > velocidade nesses passes).

Posições: todo nó carrega `l`/`c` (linha/coluna 1-based). Todo nó ganha um
`id` inteiro sequencial atribuído pelo parser — é a chave dos mapas do
resolver (a Rust usa `Pos` como chave; aqui `id` é mais barato e único).

## 4. Serialização entre passes e formatos de dump

Dentro de um processo do nebforge não há serialização entre passes: são
dicts/listas em memória. As únicas fronteiras com bytes são:

1. **Bytecode final** — formato `NEBVM1` idêntico ao do rustneb
   (`src/bytecode.rs` é a especificação). Exige escrita binária (ver G1).
2. **Payload do `.exe`** — v2 (`NEBULA_EXE_PAYLOAD_V2`, versão, checksum
   FNV-1a, nome, bytecode), montado pelo driver escrevendo
   `stub_bytes + payload` onde `stub_bytes` é a cópia do executável atual
   (ver §6, questão aberta).
3. **Dumps de teste** (8.2/8.3): formato S-expression em uma linha por
   arquivo, definido aqui e implementado dos dois lados:
   - Token: `(tok <kind> <valor-json> <l>:<c>)`, um por linha.
   - AST: `(modulo <stmt>...)`; nó: `(<etiqueta> <campos em ordem fixa> @l:c)`;
     literais com texto escapado como JSON mínimo (`"`→`\"`, `\`→`\\`,
     controles → `\n`/`\t`/`\r`).
   - IR: mesmo espírito (`neb ir` do rustneb já imprime um formato textual;
     o nebforge deve gerar o *mesmo* texto a partir da sua IR — assim o
     teste diferencial é literal, sem normalização).

O rustneb hoje não tem `dump-ast`; ele será adicionado ao S0 em 8.2
(ferramenta nova, sem mudança de linguagem) gerando exatamente este formato.

## 5. Estratégia de erros

- Erros do nebforge são valores levantados com `levantar
  "ErroSintaxe"`/`"ErroNome"` etc. e detalhes já formatados como
  `"<detalhe> (arquivo, linha L, coluna C)"` — o dict de erro do `capturar`
  expõe `mensagem`, `tipo`, `linha`, `coluna`, `arquivo`, então o driver
  imprime no mesmo formato de duas linhas do `neb` (sem trecho de código:
  o nebforge não tem a fonte inteira indexada por linha... ele tem — pode
  anexar a linha como o rustneb faz; decisão de formato em 8.2 ao comparar).
- Posições vêm dos tokens/nós (campos `l`/`c`). Erros de lexer usam a
  posição do token/caractere corrente, igual ao Rust.
- Saída em erro: mensagem em stderr via `falar` para stderr não existe —
  o driver usa `escrever` em `saida_de_erro`? **Não existe stdlib p/ stderr**
  (ver G9). Provisório: mensagens promovidas a erro => `sair(1)` após
  imprimir com `falar` (stdout). A paridade byte-a-byte de stderr fica
  para quando G9 for resolvido (ou aceitamos a divergência documentada).

## 6. Questões de design em aberto (decidir antes/depois de 8.1)

- **D1 — alvo do `.exe`:** o payload v2 roda no stub S0 (cópia do binário
  `neb`). Um `.exe` feito pelo nebforge em execução teria de copiar *o
  próprio executável em execução* (que, bootstrapado, é um payload sobre
  o stub S0 — copiar a si mesmo inclui o payload antigo, que precisa ser
  removido: remover payload v2/v3 validados, como o `strip_old_payload`
  do Rust). Funciona, mas o stub carrega o runtime Rust inteiro.
  Alternativa 8.4 (decisão sua): (a) bytecode + stub, (b) emissor x86-64
  à mão em Nebula, (c) plugin C-ABI. **Não decidido.**
- **D2 — comando `run` do driver:** executar bytecode de dentro do nebforge
  exige uma VM em Nebula ou spawn de processo (G8). Proposta em 8.5.

## 7. Lacunas de linguagem/stdlib (propostas mínimas — aguardam aprovação)

- **G1 — bytes binários (bloqueante p/ 8.4).** Hoje só há texto
  (`ler_arquivo`/`escrever_arquivo` em UTF-8); escrever bytes ≥128 via
  `caractere()` corrompe em UTF-8. Proposta: em rustneb, `ler_bytes(path)
  -> lista[int]` e `escrever_bytes(path, lista[int])` (módulo embutido,
  com testes). Sem isso o nebforge não emite bytecode/payload.
- **G2 — indexação de string O(n) por acesso (bloqueante de desempenho).**
  `s[i]` coleta todos os chars a cada acesso nos 3 engines; medir:
  varredura de 430 KB caractere a caractere não terminou em minutos.
  Workaround sem mudar a linguagem: `fonte.dividir("")` uma vez → lista
  de chars O(n) total, índice O(1). Proposta: usar o workaround no lexer
  do nebforge (8.2) e, opcionalmente, corrigir no rustneb com cache de
  chars em `Value::Str` (mudança interna, com bench antes/depois em 8.1).
- **G3 — spawn de processos.** Sem `sistema`/`executar`, o driver não
  roda subprocessos (relevante p/ D2 e p/ `neb test` interno ser portado).
  Proposta: `executar(programa, argumentos) -> inteiro` (código de saída)
  na stdlib do rustneb. **Requer sua aprovação** (superfície nova).
- **G4 — stderr.** Sem escrita em stderr, paridade de mensagens do driver
  é impossível. Proposta: `escrever_erro(texto)` (ou retorno de `falar`
  em fd específico). Requer aprovação (mudança de stdlib pequena).
- **G5 — limite de recursão (2000 frames).** Parser/resolver recursivos
  em Nebula estouram muito antes do Rust (pilha de 512 MB). Expressões
  encadeadas são loops nos dois parsers, mas aninhamento `(((((...` e
  chamadas aninhadas consomem frames dos dois lados. Hoje o corpus é
  raso. Proposta: medir em 8.2 (teste com 500 parênteses); só propor
  mudança (ex.: elevar o limite nos engines) se o corpus exigir.
- **G6 — ordenação com comparador.** `ordenar` existe (sem comparador).
  Nenhum uso claro no bootstrap; dumps seguem a ordem da AST. Sem proposta.
- **G7 — pattern matching / enums.** Inexistentes; cadeias `se t == ...`
  resolvem. Sem proposta por enquanto.
- **G8 — VM em Nebula p/ o comando `run`.** Ver D2. Proposta só em 8.5.
- **G9 — saída em stderr** = G4 (mesma proposta).
- **G10 — bits/overflow/arquivos/args:** já existem (bit_e/bit_ou/bit_xor/
  deslocar_*, overflow vira erro, ler/escrever/listar/existe,
  `argumentos()`, `sair(n)`). Sem lacuna.
- **G11 — construtor de strings eficiente:** concatenação repetida é
  O(n²); usar lista + `juntar` (já existe) nos dumps. Sem lacuna.

## 8. Riscos de memória/velocidade (medições em 8.0, release, esta máquina)

- Corpus sintético de 430 KB (3000 funções): `neb check` (lex+parse+resolve
  no Rust) **0,22 s**; `neb ir` (+lowering+dump de 2,4 MB) **0,33 s**.
- Varredura em Nebula via `s[i]`: **não terminou** em minutos p/ 430 KB
  (O(n²) de G2) — o lexer do nebforge **deve** usar a lista de chars (G2).
- Estimativa de bootstrap: NF-src ~80–100 KB (~3.000 linhas). Passes em
  Nebula rodando no S0 nativo tendem a 20–100× mais lentos que o Rust:
  ordem de **10–60 s por estágio** de compilação. Dentro do limite de
  “poucos minutos” do roteiro; confirmar na prática em 8.2.
- Memória: AST como dicts (um HashMap por nó). 430 KB de fonte ≈ 30 mil nós
  ≈ dezenas de MB — ok. O risco é o lexer com lista de chars de uma string
  de 430 mil chars: cada char vira uma `string` de 1 char (objeto) — ainda
  assim dezenas de MB, aceitável; lexer por `subtexto` em janelas é a
  alternativa se a memória apertar.
- Determinismo: dicts da Nebula preservam ordem de inserção; dumps seguem
  a AST; ids de nó são sequenciais. Nenhuma fonte de não-determinismo
  conhecida no formato de saída.

## 9. Plano de velocidade e features para o bootstrap

Prioridade real do que um compilador-em-Nebula precisa para ser viável,
não uma lista de desejos geral da linguagem:

| # | Item | Por que o bootstrap precisa | Proposta mínima | Custo/risco |
|---|---|---|---|---|
| F1 | **Bytes** (G1) | emitir bytecode/payload; lexar fonte como bytes é o caminho rápido | `ler_bytes`/`escrever_bytes` (lista de ints 0–255) na stdlib do rustneb, com testes nos 4 engines | Baixo: primitivas sobre `Vec<u8>` existente — **feito em 8.1** |
| F2 | **Stderr** (G4) | paridade byte-a-byte das mensagens do driver | `escrever_erro(texto)` na stdlib (sem quebra de linha) | Baixo: um `eprint!` — **feito em 8.1** |
| F3 | **Lexer rápido** (G2) | `s[i]` é O(n) por acesso (medido: scan de 430 KB não terminou) | curto prazo: `dividir("")` (lista de chars) ou F1 (bytes); médio prazo só se medir necessidade: cache de chars em `Value::Str` no rustneb (refactor grande — só com bench) | Workaround: zero mudança de linguagem |
| F4 | **Recursão do parser** (G5) | limite de 2000 frames dos engines vs. aninhamento | medir o aninhamento máximo do corpus em 8.2; parser com precedência-climbing iterativo onde o Rust também é loop (`+`, `*`, comparações já são loops nos dois) | Baixo se o corpus for raso |
| F5 | **VM em Nebula p/ `run`** (G8/D2) | `nebforge run` precisa executar o que compilou sem depender de um `neb` externo na máquina do usuário | portar um interpretador do bytecode (nosso formato) para Nebula em 8.5 — autossuficiente e valida o formato | Médio: ~600 linhas; dispensa spawn (G3) |
| F6 | **Spawn de processos** (G3) | só seria necessário com a alternativa ao F5 | **recomendação: não fazer** — F5 cobre o `run` sem superfície nova no rustneb; spawn fica como ferramenta opcional futura | — |
| F7 | **Dump-ast no S0** | testes diferenciais de 8.2 comparam texto idêntico | comando `neb dump-ast` no rustneb gerando o formato do §4 (ferramenta, não linguagem) | Baixo |
| F8 | **Builders de texto** | dumps e fontes geradas por concatenação repetida viram O(n²) | convenção: acumular em lista + `juntar` (já existe); sem mudança | Zero |
| F9 | **Comparador em `ordenar`** | nenhum uso identificado (dumps seguem a AST; listas já ordenam valores homogêneos) | **não fazer** até aparecer uso | — |
| F10 | **Pattern matching / enums** | cadeias `se t == "..."` funcionam; custo é verbosidade | **não fazer**; reavaliar se o parser ficar ilegível | — |

Orçamentos de tempo (metas, não promessas): S0 compila NF-src em < 60 s;
cada estágio do bootstrap < 120 s; script completo < 5 min. A folga vem de
o S0 rodar o nebforge pelo backend nativo (padrão) e de os passes serem
majoritariamente loops simples sobre listas/dicts. Se 8.2 medir acima
disso, as alavancas são F3 (bytes no lexer) e evitar `s[i]` em hot loops —
não micro-otimizar a linguagem inteira antes da hora.

Ordem sugerida de implementação (após aprovação):

1. **8.1**: F1 (bytes) + F2 (stderr) no rustneb, com testes — são as únicas
   adições de linguagem/stdlib bloqueantes. F3 fica como workaround
   documentado (bytes do F1 resolvem o lexer sem tocar em `Value::Str`).
2. **8.2**: lexer sobre lista de bytes (ints) — rápido e imune ao G2.
3. **8.5**: F5 (VM em Nebula) para o comando `run`; F6 (spawn) só se o
   F5 se mostrar inviável por algum motivo concreto.
