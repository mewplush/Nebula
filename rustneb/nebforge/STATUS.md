# nebforge — STATUS

- **Sub-estágio atual:** 8.6 concluído (ponto fixo S2==S3) — seguindo p/ 8.7
- **Branch:** `nebforge`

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

- **8.3**: `resolver.neb` + `lowering.neb` + `irdump.neb` + driver
  `dumpir.neb`. Dumps de IR byte-idênticos vs `neb build --emit-ir`:
  123/123 arquivos (incl. _big.neb de 429 KB; NF levou 350 s vs 0,85 s).
- **8.4**: `bytecode.neb` — emissor NEBVM1 byte-idêntico (96/96
  comparáveis); floats codificados por aritmética (bits IEEE754).
  Decisão D1 tomada: **(a) bytecode + stub** — o modo `--build-native`
  do nebforge emite o payload v2 (bytecode), pois reimplementar o
  Cranelift em Nebula é inviável; os .exe gerados rodam idênticos.
- **8.5**: `vm.neb` (interpretador de IR em Nebula) + `loader.neb`
  (decodificador + descoberta recursiva de módulos) + `driver.neb`
  (run/build-vm/build-native) + `runprog.neb` (driver de teste com
  formatação de erros igual ao S0). Diferencial: 102/103 programas
  idênticos em stdout/stderr/exit (só `prog_argumentos`, argv difere
  por construção). `.exe` VM gerado pelo NF é byte-idêntico ao do S0.
- **8.6**: `scripts/bootstrap.{ps1,sh}` — S0→S1→S2→S3 com ponto fixo
  **S2 == S3 byte-idêntico** verificado (SHA256 igual). O programa
  compilado é o próprio driver (`runprog.neb`).
- **Stage 12.0–12.3** (`docs/STAGE12_DESIGN.md`): emissor x86-64 em
  Nebula (`x86.neb`, byte-idêntico ao `ml64` na sequência de referência),
  escritor PE (`pe.neb`, exe roda `ExitProcess(42)`) e codegen v1
  inteiro (`codegen.neb`; driver `--build-native-nebforge`): fib=55,
  ops=43, 6 args=231 por exit code, inclusive gerado pelo S2
  auto-hospedado. Bootstrap segue verde.
- **Stage 12.4/12.5 (PE)**: `.data` + blob de texto no `MontadorPE`;
  helpers `_rt_escrever`/`_rt_printint` emitidos pelo codegen
  (`WriteFile`/`GetStdHandle` via IAT, `VirtualAlloc` p/ listas);
  `falar`/`escrever`/`tamanho`, `ConstStr`, globais inteiros, `MakeList`,
  `IndexGet/Set`, `IterInit/Advance`. Verificado por stdout/exit
  (ola, lista=130/4/4, −42/0/7, global=42, fib/ops/seis regressão).
  Bootstrap verde (hash `357A6101…`).
- **Stage 12.6/12.7/12.8**: bench 20M — novo 0,165s vs Cranelift
  0,376s (mediana; microbench de laço, ref inclui startup). Fix do
  buffer do `_rt_printint` (sobrepunha slots de controle). ELF
  (`--build-linux`, syscalls) e Mach-O (`--build-mac`, LC_MAIN)
  gerados; ELF **executado em Linux real** via GitHub Actions
  (`.github/workflows/stage12-elf.yml`, run verde 2m21s: ola/lista/
  global conferidos); Mach-O **executado no CI macOS** (job `macho`
  verde: assinatura ad-hoc própria + DYLINKER/DYLIB + LINKEDIT
  alinhado à página).
  Bootstrap verde
  (hash `11A6E9C9…`); S2 gera PE (fib=55).
- **Stage 12.5 (amplo)**: floats XMM + impressão 6 casas; dicts chave
  texto via runtime Nebula (cadeia de pares); `try/catch` com pilha de
  handlers na `.data`; closures por cópia (tabela de endereços);
  classes/métodos sem herança (instância `[classe, campos]`, bound
  `[fid, esse, 1]`). Regressão 13/13; bootstrap `53246EB5…`.
- **Stage 12.6 (bench ampliado)**: loop20M 0,165s, fib25 0,015s,
  lista 0,021s (vs ref 0,376/1,789/0,231) — alocador adiado com dados.
- **Stage 12.6 (alocador)**: alocador por bloco básico (R12–R15, sem
  chamadas no bloco, derrama antes de chamadas ao runtime):
  loop 0,09s, fib 0,010s, lista 0,015s; regressão 13/13.
- **Stage 13 (LSP em Nebula, fases A+B)**: `lsp.neb` (~3.300 linhas) —
  JSON-RPC/stdio com framing exato via `entrada_bytes`, diagnósticos
  de sintaxe/resolver, modelo de símbolos/escopos (porte de
  `nebanalysis/walk.rs`: escopos, tipos inferidos/anotados, docstrings
  por comentário, classes/herança, imports com índice de módulo sob
  demanda) e requests hover/definition/completion/documentSymbol/
  signatureHelp/foldingRange/references/documentHighlight/
  prepareRename/rename/workspaceSymbol/semanticTokens em paridade
  com o servidor Rust (harness diferencial cliente LSP ×2 motores:
  21/27 respostas byte-idênticas; os diffs restantes são quirks do
  reparo de erro do Rust — o Nebula devolve outline/refs completos em
  doc quebrado, onde o Rust trunca). Tabela de builtins gerada de
  `BUILTINS.md` por `scripts/gen_lsp_builtins.py`
  (`nebforge/lsp_builtins.neb`). `neb lsp --nebula` sobe o servidor
  Nebula pelo CLI (extensão: `nebula.serverArgs = ["lsp", "--nebula"]`).
  Fase C (lint NEB001–NEB502 completo, config `.neblint`, supressão
  `# neb-ignore`, codeAction quickfix/organizeImports) e formatting
  (porte de `nebrt/fmt.rs`) concluídas e conferidas diferencialmente
  (12/12 probes de lint idênticos; formatting idêntico em 8/8
  arquivos; codeAction idêntico). Extensão 1.0.10 instalada com o
  LSP Nebula como padrão. Validação em corpus concluída:
  **diagnósticos idênticos ao Rust em 144/144 arquivos**
  (`tests/` + `stdlib/`). Publish em arquivo grande da stdlib:
  ~2s (cache de módulos por caminho+fonte; sem o cache, a cadeia de
  imports era reanalisada a cada arquivo).
- **Reorganização**: `compilador/` (front+VM), `nativo/` (emissores
  x86-64/PE/ELF/Mach-O + runtime), `ferramentas/` (dumpários/util);
  loaders (Rust, VM, lint) buscam `<modulo>` nessas subpastas.

## Próximo

1. **8.7**: trusting-trust (auditoria do seed), seed versionado,
   `BOOTSTRAP.md`, CI.
2. **Stage 9** (autorizado): LSP/linter/extensão VS Code (9.0–9.9),
   com `lsp/STATUS.md`.

## Questões abertas (aguardando decisão)

- (resolvido) F1/F2 aprovados e feitos em 8.1.
- G2: workaround com bytes (recomendado) vs. cache de chars em `Value::Str`.
- (resolvido em 8.4) D1 = (a) bytecode+stub: payload v2 nos dois modos
  de build do nebforge; semântica idêntica, sem reimplementar Cranelift.
- G3/F6 (spawn): recomendação é **não** fazer; `run` via VM em Nebula (F5).

## Bugs/limitações conhecidos relevantes ao bootstrap

- `s[i]` em string é O(n) por acesso nos 4 engines (G2).
- Limite de recursão 2000 frames em todos os engines (G5).
- `.exe` gerado não foi verificado em máquina limpa (carregado de 8.5).

## Correção do backend nativo (passes 4–7, dez/2026)

Varredura diferencial sobre `tests/test_*.neb` (backend novo vs
interpretador): **45 ok, 34 erro-limpo, 28 gen-other (erro limpo de
geração), 0 divergências de saída, 6 interp-falha** (o próprio
interpretador falha) e **1 crash restante**: `test_dict_hash_keys`
(chaves mistas de tipos diferentes no mesmo dict). Esse é hoje o
único item conhecido: exige valores etiquetados na representação,
mudança grande e arriscada — fica documentado como o único restante.

Correções que fecharam as divergências:

- **Votos de parâmetro só entre funções do usuário**: chamadas bound
  (`d.apagar("a")`) deslocavam os votos e marcavam o receptor como
  texto dentro do runtime — era a causa de `apagar`/`contem` em loop
  infinito silencioso.
- **Objetos de erro completos**: `{mensagem, tipo, arquivo, linha,
  coluna}` via `_rt_criar_erro`; chave ausente levanta
  `Chave '<k>' não encontrada` igual ao interpretador.
- **Iteração sobre texto** (`para cada c em "ab"`): 1 caractere por
  item, como texto de 1 byte.
- **Igualdade profunda de listas** (`_rt_lista_igual` recursiva com
  heurística de forma `_rt_eh_texto`/`_rt_eh_lista` — valores não têm
  etiqueta; inteiros pequenos nunca são desreferenciados).
- **Checagem de anotação em chamada direta**: argumento rastreado
  definitivamente incompatível levanta
  `argumento N de '<func>' esperado <tipo>` (capturável). Escopo:
  só tipos simples (`inteiro/texto/real/booleano/lista/dicionário`),
  sem uniões/opcionais, e só chamadas diretas a função.
- **Concatenação de texto dinâmica** (`a + b` com ambos rastreados):
  aloca `[lenA+lenB]` e copia bytes; destino rastreado como texto
  (inclui globais via `globais_texto`).
- **`texto(inteiro)`** no backend (`_rt_texto_de_inteiro`) e destino
  de `texto()` rastreado como texto na análise.
- **`tamanho(dicionario)`** roteia para `_rt_dict_tamanho`.
- **Modo de dict dinâmico**: dict vazio adota o modo (texto/inteiro)
  na primeira inserção via `_rt_eh_texto` da chave
  (`_rt_dict_guardar`); textos do blob (offsets não alinhados) são
  reconhecidos.
- **Pausa ao sair sob duplo-clique (PE)**: o entry detecta o pai
  Explorer via Toolhelp32 (`CreateToolhelp32Snapshot`) e, nesse caso,
  imprime `Pressione ESC para sair...` e aguarda ESC/ENTER (EOF não
  trava) antes do `ExitProcess` — sem isso, programas de console
  gerados pelo NebForge fecham a janela no duplo-clique antes de
  serem lidos. Do terminal, o comportamento é o normal (sem pausa).

Bootstrap verde após cada lote; hash do ponto fixo
`A8666903…` (11/dez/2026). Substituição do S0 pelo S3 verificada
(mesmo hash partindo do artefato S3) e geração nativa autônoma pelo
S3 — ver `BOOTSTRAP.md`.

Projetos de capacidade em `projetos/` (saída idêntica interpretador
× NebForge): `jogo-da-velha` (minimax), `sudoku` (backtracking +
contagem de soluções), `urna` (apuracao/ranking), `agenda`
(classes + listas paralelas), `frequencia-texto`, `primos` (crivo),
`fibonacci-memo`.

## Backend nativo: multi-módulo + builtins de SO + LSP nativo (11/dez/2026)

- **Builds nativas multi-módulo**: o driver funde as IRs de todos os
  módulos (renumeração de fids, `MakeFunc`/`MakeClass`), o codegen
  resolve globais por módulo (chaves `mi:nome` + bindings de import:
  bare = exports públicos, nomeado = listado, alias = `@modulo`),
  imports dentro de função não vazam para o módulo, e o loader busca
  também `stdlib/` e o `stdlib/` ao lado do executável (espelhado no
  loader Rust/Nebula, `nebanalysis` e LSP). Variádicos empacotam no
  chamador (direto e bound; ctor variádico via caminho inline).
- **Builtins novos no backend** (antes: erro limpo de geração):
  `entrada_bytes`/`_rt_ler_byte_stdin`, `ler_bytes` (bytes crus
  expandidos para qwords; tamanhos via `GetFileSize`/lseek),
  `arquivo_existe`, `variavel_ambiente`/`ambiente` (PE + ELF via
  `/proc/self/environ`), `argumentos` (PE sem argv0, como o Rust;
  ELF pela stack inicial), `sair`, `escrever_erro`, `listar_diretorio`
  (PE via `FindFirstFileA`/`FindNextFileA`, ordenado), bitwise
  (`bit_e`/`bit_ou`/`bit_ou_exclusivo`/`deslocar_esquerda`/
  `deslocar_direita` aritmético), `real` (parser decimal no runtime),
  `piso`/`teto`/`arredondar`/`absoluto`, `inteiro(texto)` (parser no
  runtime). Listas crescem além de uma página: alocação com commit de
  64KB (PE) / mmap de 1MB (ELF) e commit sob demanda no anexar (PE).
- **Semântica alinhada ao interpretador**: `tipo()` devolve
  `número`/`string`/`dicionário`/`booleano` (também no caminho
  dinâmico `_rt_tipo_de`, com detecção de dict/lista/texto);
  globais inteiros/reais votados (`globais_int`/`globais_float`);
  igualdade texto×dinâmico e dinâmico×dinâmico via `_rt_eh_texto`;
  iteração de texto dinâmica via teste `_rt_eh_texto` no
  `IterAdvance`; concat texto+inteiro (conversão) e texto+nulo
  (`"nulo"`); forma property-style de `maiusculo`/`minusculo`/
  `limpar`/`tamanho` (invoca no `MemberGet`, como no interpretador);
  despacho de métodos de classe conhecidos no `MemberGet` (estáticos
  inclusos); voto de retorno semeado pela anotação (`retorno_tipo`
  no lowering); impressão de `INT64_MIN` corrigida.
- **LSP em Nebula compilado como PE nativo** (`nebforge/lsp.neb` →
  `lsp-nativo.exe` via S3): `initialize`/`shutdown`/`exit` respondem
  em ~0,1s no total (VM/Cranelift: segundos de startup). Divergências
  conhecidas nessa serialização: booleanos saem como `1`/`null` e
  listas vazias como `""` (valores dinâmicos sem etiqueta — limitação
  de representação, sem crash). O caminho padrão continua sendo o
  servidor VM via `neb lsp --nebula`; o PE nativo é prova de conceito
  funcional (crasha na análise profunda de alguns arquivos grandes,
  ex. `didOpen` de `test_stdlib_tier2.neb`).
- **Snippets do LSP**: corpos com `${...}` escapados (`\$`) — eram
  interpretados como interpolação Nebula nos três motores.

Limitações restantes do backend (além de `test_dict_hash_keys`):
`ler_bytes`/`listar_diretorio`/`variavel_ambiente` sem suporte em
Mach-O (erro limpo de geração); listas com >~8000 itens dependem de
commit sob demanda no PE (caminho ainda frágil); dispatcher variádico
genérico não empacota; captura de closure por cópia; sem objetos
nativos (`janela`) no backend novo. Varredura diferencial final
sobre `tests/test_*.neb` (backend novo × interpretador): **59 ok,
37 erro-limpo, 7 gen-other, 8 interp-falha, 2 crash
(`test_dict_hash_keys` e `test_stdlib_colecoes` — este agora gera e
roda até a seção Matriz, com divergências residuais de impressão de
textos dinâmicos), 1 diverge (`test_stdlib_texto`: `maiusculo` de
não-ASCII byte a byte)**.
