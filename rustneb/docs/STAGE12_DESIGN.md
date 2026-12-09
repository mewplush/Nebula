# Stage 12 — Emissor x86-64 do Nebforge (compilador nativo em Nebula)

**Estado:** aprovado (2026-12-09) — runtime faseado (ABI `RuntimeTable`
primeiro, runtime portado à Nebula depois) + Windows primeiro.
**Progresso:** 12.0 ✓ · 12.1 ✓ (byte-idêntico ao `ml64`) · 12.2 ✓
(PE `ExitProcess(42)`) · 12.3 ✓ (codegen inteiro) · 12.4/12.5 ✓-parcial
(PE sem stub: texto/listas/globais/`falar`/`tamanho`; helpers de runtime
são asm emitido pelo codegen — porte p/ fonte Nebula continua aberto) ·
12.4 ✓ (runtime em `nebforge/runtime.neb` compilado pelo próprio
codegen — `_rt_imprimir_inteiro`/`_rt_escrever_texto` em Nebula via
intrínseco `_rt_escrever_pedaco`; fallback asm mantido) ·
12.6 ✓-parcial (bench publicado; alocador de registradores não feito) ·
12.7 ✓ (ELF executado em Linux real via GitHub Actions
`.github/workflows/stage12-elf.yml`: ola/lista/global com saída
conferida, run verde em 2m21s) · 12.8 ✓-estrutural (Mach-O validado
estruturalmente; sem máquina macOS p/ executar).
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

### 12.5 — Paridade completa de IR
Fechamentos/capturas, classes e métodos, `mapear`/`filtrar`, imports,
`try/catch` com unwinding, objetos nativos (janela), erros com
posição. **Aceite:** corpus de ouro inteiro verde neste backend.

### 12.6 — Otimização ✓-parcial (bench; sem alocador ainda)
Loop 20M (`soma 0..19999999`, mediana de 3, mesma saída
`199999990000000`): backend novo (frames ingênuos) **0,165s** vs
Cranelift **0,376s** nesta máquina — microbench de laço puro (o ref
inclui startup do runtime Rust); não generalizar. Alocador de
registradores fica como próximo passo de otimização, guiado por
este bench. O bench também pegou um bug real: buffer de dígitos do
`_rt_printint` se sobrepunha aos slots de controle (número longo
corrompia saída) — corrigido (quadro 96B, buffer no topo) e
revalidado (stdout dos testes PE + S2).

### 12.7 — Linux ELF
Escritor ELF64, ABI SysV, link dinâmico glibc. **Aceite:** binário
roda em Linux (CI ou máquina) com o mesmo corpus.

### 12.8 — macOS Mach-O
Escritor Mach-O + assinatura ad-hoc; x86-64 primeiro, arm64 como
emissor-irmão quando houver demanda. Notarização fora de escopo.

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
