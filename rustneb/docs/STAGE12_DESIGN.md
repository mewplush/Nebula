# Stage 12 — Emissor x86-64 do Nebforge (compilador nativo em Nebula)

**Estado:** aprovado (2026-12-09) — runtime faseado (ABI `RuntimeTable`
primeiro, runtime portado à Nebula depois) + Windows primeiro.
**Progresso:** 12.0 ✓ · 12.1 ✓ (byte-idêntico ao `ml64`) · 12.2 ✓
(PE `ExitProcess(42)`) · 12.3 ✓ (codegen inteiro) · 12.4 ✓ (runtime em
`nebforge/runtime.neb` compilado pelo próprio codegen; intrínsecos
`_rt_escrever_pedaco`/`_rt_ler_byte`/`_rt_levantar`; fallback asm) ·
12.5 ✓-amplo (floats XMM, dicts de texto, `try/catch` com unwinding,
closures por cópia, classes/métodos **com herança** + `mapear`/
`filtrar` como instr. + construtor até 6 args — ver §12.5; faltam
dicts por parâmetro, objetos nativos) · 12.6 ✓-parcial (bench ampliado
publicado; alocador adiado com dados — ver §12.6) · 12.7 ✓ (ELF
executado em Linux real via GitHub Actions; job PE/Windows verde no
CI) · 12.8 ✓ (Mach-O executado em macOS real via CI: assinatura ad-hoc
própria + `LC_LOAD_DYLINKER`/`LC_LOAD_DYLIB` + segmentos
PAGEZERO/TEXT/DATA/LINKEDIT; os 3 programas conferem saída).
**Objetivo:** o Nebforge deixar de ser só compilador para bytecode
(payload sobre stub Rust) e passar a **emitir código de máquina x86-64**,
com executáveis PE produzidos sem nenhuma ferramenta externa — o
compilador da linguagem, escrito na linguagem, até o fim da cadeia.

## 1. Onde estamos

- **Backend nativo atual é Rust**: AST → IR → Cranelift → código de
  máquina, dentro do `neb.exe`. É um compilador real, mas de propriedade
  do Rust.
- **Nebforge** (o compilador em Nebula) emite **bytecode** `NEBVM2`;
  o `.exe` é `stub_bytes + payload`, onde o stub é uma cópia do
  executável em execução (quine-like). Ponto fixo S2==S3 verificado a
  cada bootstrap: a partir do S1, a Nebula compila a si mesma.
- A dependência residual é a **semente**: o binário S0 (Rust) é o
  ancestral de todos os stubs. Runtime (VM, backend, LSP) mora nele.

## 2. O que é "ter um compilador de verdade" aqui

Três camadas, por ordem de dificuldade crescente:

1. **Emissor de código de máquina** — bytes x86-64 corretos para a IR.
2. **Linker/emissor de PE** — headers, seções, imports, relocações:
   um `.exe` que o Windows carrega sem ferramenta externa.
3. **Runtime** — para que o `.exe` não precise mais carregar o stub
   Rust inteiro: primitivas (alocação, texto, lista, dicionário,
   ambiente, erros) escritas na Nebula e ligadas pelo próprio emissor.

As camadas 1–2 com a ABI `RuntimeTable` v4 existente já entregam
"compilador nativo da Nebula de ponta a ponta" para o usuário final
(ela compila e roda sem Rust nenhum no processo). A camada 3 é o que
transforma isso em independência estrutural do Rust.

## 3. Decisões

- **D12.1 — Runtime faseado.** 12.1–12.3 emitem chamadas pela ABI
  `RuntimeTable` v4 atual (mesmo contrato do backend Cranelift).
  O porte do runtime para Nebula é o gate 12.4, com critério de saída
  explícito (exe sem stub, < 2 MB, suíte de ouro verde no novo backend).
- **D12.2 — PE direto, sem linker externo.** O Nebforge escreve o PE:
  headers DOS/PE/COFF, seções `.text`/`.rdata`, tabela de imports
  (`kernel32` mínimo), relocações `DIR64`, entry point. Nenhum
  `link.exe`/`ld` envolvido — regra do projeto (zero ferramenta externa).
- **D12.3 — Windows x64 primeiro.** Convenção Microsoft x64 (shadow
  space, alinhamento de pilha), PE. Linux/ELF (12.7) e macOS/Mach-O (12.8)
  depois; arm64 é um emissor separado, fora deste estágio.
- **D12.4 — Frames ingênuos primeiro.** Endereçamento por slots de
  stack (sem alocador de registradores) até a paridade de correção;
  alocador de registradores e inlining entram só em 12.6, guiados por
  benchmark contra o Cranelift. Correção antes de velocidade.
- **D12.5 — Backend duplo durante a transição.** O caminho bytecode
  (payload+stub) e o Cranelift continuam vivos como oráculo; o novo
  emissor vira padrão só após paridade no corpus de ouro. Bootstrap
  mantém S2==S3 o tempo todo.
- **D12.6 — Differential testing como método.** Cada instrução/bloco do
  emissor é conferido byte a byte contra `ml64` (só desenvolvimento;
  o produto não usa nada disso) e cada programa, contra os goldens dos
  outros motores. O corpus existente (`tests/test_*.neb`) é o alvo.

## 4. Fases

### 12.0 — Este RFC ✓
Critérios de aceite por fase (abaixo) viram checklist de saída.

### 12.1 — Codificador x86-64 (`nebforge/x86.neb`)
Classe `CodificadorX86`: buffer de bytes + REX/ModRM/SIB, `mov/add/sub/
cmp/test` registrador↔registrador, `mov` imediato (32/64), `push/pop`,
`jmp`/`jcc`/`call` relativos com patch, `ret`/`nop`, constantes de
registrador. **Aceite:** sequência representativa byte-idêntica à do
`ml64` (dev-only) + patch de desvio conferido por cálculo manual.

### 12.2 — Escritor PE (`nebforge/pe.neb`)
Headers, seções, imports mínimos, relocações, entry point.
**Aceite:** PE que o Windows carrega e que executa `ExitProcess` /
imprime via chamada de runtime; `dumpbin` valida a estrutura.

### 12.3 — Codegen v1 (subset da IR) ✓
Entregue (`nebforge/codegen.neb`, modo `--build-native-nebforge` do
driver): frames ingênuos `[rbp−…]` (casa por registrador/slot IR),
constantes inteiras/booleanas/nulo, locais por slot, chamadas diretas
a funções conhecidas (análise `regfunc/slotfunc/globfunc`; args 1–4 em
registradores, 5+ na pilha), aritmética/comparação/`e`/`ou`/`nao`/`neg`
inteira **inline** (sem helpers — decisão: inline p/ inteiros, helpers
da ABI só quando tipos não-inteiros entrarem), desvios/retorno, entry
stub → `<main>` (+ `principal`) → `ExitProcess(resultado)`. Fora do
subconjunto => erro explícito `12.3 nao suportado: …`.
**Verificação (exit codes):** fib recursivo=55, laço+ops=43, 6 args
(pilha)=231; erro limpo p/ `ConstStr`; gerado também pelo S2
auto-hospedado (bootstrap S2==S3 verde, hash `421EE8AB…`).
**Fica p/ 12.5:** tipos não-inteiros via runtime, globais de valor,
closures/capturas, métodos, `try`, listas/texto — o aceite original
("corpus de ouro inteiro") é reavaliado em 12.5, não neste gate.

### 12.4 — Runtime em Nebula (gate estrutural)
Primitivas do runtime escritas no subconjunto que o emissor suporta,
compiladas pelo próprio Nebforge e ligadas no PE (sem stub Rust).
**Aceite:** exe < 2 MB sem bytes do `neb.exe`; suíte de ouro verde
sobre ele; decisão de aposentadoria do stub vai para RFC própria.

### 12.5 — Paridade completa de IR ✓-amplo
Entregue: **floats** (XMM: `movsd/addsd/subsd/mulsd/divsd/comisd/
cvttsd2si/cvtsi2sd/xorpd`; bits IEEE754 de literais computados no
codegen; impressão com 6 casas via runtime Nebula); **dicionários de
chave texto** (runtime em Nebula: lista encadeada de pares; chave
ausente levanta como na referência); **`try/catch`** (pilha de
handlers na `.data`, restaura `rbp/rsp` e salta — nunca SEH; var de
captura recebe o texto do nome do erro); **closures** (capturas
por cópia p/ lista no heap + tabela de endereços; mutação via
`StoreCapture` persiste entre chamadas da mesma closure, mas não
é vista pelo escopo externo — divergência documentada);
**classes/métodos com herança** (instância = `[classe, campos]`;
classe = `[tag, métodos, defaults_fid, pai]`; busca de método sobe a
cadeia de pais; `super.x` via proxy `[pai, campos_do_esse]`;
construtor até 6 args) e **`MapCall`** (`mapear` muta e retorna a
lista; `filtrar` compacta no lugar — loops de código gerado com
chamada genérica por item). Regressão consolidada 13/13 + herança/
MapCall conferidos contra o interpretador. **Resta fora:** dicts
fornecidos por parâmetro (tipo não rastreável na IR), objetos
nativos (janela), erros com posição rica, texto dinâmico retornado
de função impresso via `falar` (só constantes/captura de erro são
rastreados).

### 12.6 — Otimização ✓ (bench ampliado + alocador por bloco)
Medianas de 3, mesma saída, nesta máquina (ref = `neb build` atual):
loop 20M **0,09s vs ~0,4s**; fib(25) recursivo **0,010s vs ~2s**;
soma de lista (1000 itens × 2000) **0,015s vs 0,28s**. Alocador
conservador por bloco básico (R12–R15, só registradores definidos e
usados no mesmo bloco sem chamadas; derrama antes de chamadas ao
runtime) — loop 0,165s→0,09s, fib 0,015s→0,010s, lista 0,021s→0,015s
sem quebrar a regressão. Ressalva: o ref inclui checks/startup do
runtime Rust; não generalizar.

### 12.7 — Linux ELF
Escritor ELF64, ABI SysV, link dinâmico glibc. **Aceite:** binário
roda em Linux (CI ou máquina) com o mesmo corpus.

### 12.8 — macOS Mach-O ✓
Escritor Mach-O (`__PAGEZERO`/`__TEXT`/`__DATA`/`__LINKEDIT` +
`LC_MAIN` + `LC_LOAD_DYLINKER`/`LC_LOAD_DYLIB` + `LC_BUILD_VERSION`)
com **assinatura ad-hoc própria** (CodeDirectory SHA-256 em Nebula).
Verificado executando no runner macOS do CI (Apple Silicon +
Rosetta): ola/lista/global com saída conferida, job `macho` verde.
Lições do caminho: sem `LC_LOAD_DYLINKER` o dyld3 mata o processo;
`fileoff` do `__LINKEDIT` precisa ser congruente à página.

## 5. Riscos e mitigações

- **ABI/convenção de chamada Windows** (shadow space, alinhamento
  16-byte, voláteis): mitigado por testes executáveis desde 12.2 —
  não confiar só em leitura de bytes.
- **Unwinding de `try/catch`** através de frames nativos: usar a
  pilha de handlers do runtime (conjunto de registros + `longjmp`
  lógico via retorno de erro), nunca SEH do Windows na v1.
- **Escape de ciclo do bootstrap**: manter o caminho bytecode
  funcionando a cada fase (o emissor novo é aditivo até 12.5).
- **Tamanho do stub**: aceito temporariamente; 12.4 é o gate que o resolve.
- **Escopo**: 12.4 (runtime) é a fase incerta; se travar, o emissor
  12.1–12.3 já entrega compilação nativa funcional com stub — nada se perde.
