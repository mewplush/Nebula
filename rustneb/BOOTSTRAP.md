# BOOTSTRAP — construindo o nebforge a partir do zero

O nebforge é o compilador Nebula escrito em Nebula (`nebforge/*.neb`).
Ele se autocompila a partir do compilador-semente em Rust (**S0** =
binário `neb` do rustneb), passando pelo ponto fixo:

```
S0 --(compila nebforge)--> S1 --(compila nebforge)--> S2 --(compila nebforge)--> S3
                                                                    S2 == S3 (bytes)
```

## Fonte principal: o NebForge

A fonte do compilador é o **NebForge** (`nebforge/`, escrito em
Nebula): lexer/parser/resolver/lowering/VM, emissores de bytecode e
nativo (x86-64/PE/ELF/Mach-O), driver e um LSP em elaboração. O
Rust (`src/`, `nebrt/`, `nebanalysis/`) é a **semente S0**, o oráculo
de referência (interpretador + backend Cranelift) e o host do LSP
atual — não a fonte de novas funcionalidades do compilador. Mudanças
de linguagem entram primeiro no par Rust/Nebula em lockstep (mesma
semântica nos dois), e o bootstrap precisa continuar verde.

Layout de `nebforge/` (os loaders — Rust, VM em Nebula e lint do
LSP — procuram módulos pelo nome simples nessas pastas, nesta ordem
de bases: pasta do arquivo, pasta-pai, `.`, `$NEB_STDLIB`, `stdlib/`;
em cada base, a própria pasta e depois `compilador/`, `nativo/`,
`ferramentas/`):

```
nebforge/
  runprog.neb  driver.neb  lsp.neb      <- pontos de entrada
  compilador/  lexer parser resolver lowering bytecode loader vm
  nativo/      x86 pe formato codegen runtime
  ferramentas/ astfmt irdump dumpast dumpir emitbc dbgtiny10
  DESIGN.md STATUS.md SEED.md
```

## Requisitos

- Rust (para construir o S0 uma única vez): `cargo build --release`
- (Opcional) Nenhuma outra dependência: os estágios seguintes são
  executados pelo próprio bytecode gerado.

## Passo a passo (Windows)

```powershell
cd rustneb
cargo build --release
powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1
```

## Passo a passo (Unix)

```sh
cd rustneb
cargo build --release
sh scripts/bootstrap.sh
```

Saída esperada:

```
S1: S0 constroi o nebforge...
S2: S1 constroi o nebforge...
S3: S2 constroi o nebforge...
S2: <sha256>
S3: <sha256>        (idêntico ao de S2)
PONTO FIXO OK: S2 == S3
```

Os artefatos ficam em `%TEMP%\nebforge-bootstrap` (Windows) ou em
diretório temporário criado por `mktemp -d` (Unix):
`s1.exe`, `s2.exe`/`s3.exe` (iguais).

## O que cada estágio significa

| Estágio | Quem compila | Stub do .exe |
|---|---|---|
| S1 | S0 (Rust) executa o driver em Nebula via VM hospedeira | `neb.exe` (S0) |
| S2 | S1 (driver empacotado) | S1 (payload removido) |
| S3 | S2 | S2 (payload removido) |

O programa compilado nos três estágios é o próprio driver
(`nebforge/runprog.neb`, que inclui lexer, parser, resolver,
lowering, emissor de bytecode, VM e loader). O ponto fixo prova que o
código em Nebula se reproduz byte a byte sem depender do S0 além do
stub inicial.

## Verificação de integridade (trusting-trust)

Veja `nebforge/SEED.md`: registre o hash do `neb.exe` construído e
compare o payload do ponto fixo. Para defesa contra um S0 adulterado,
reconstrua o S0 com outro compilador Rust e repita o bootstrap — os
payloads devem continuar idênticos (o stub variará, o bytecode não).

## Limitações

- O `.exe` final usa o stub `neb.exe`; sem ele, o payload não roda.
- `--build-native` do nebforge emite payload v2 (bytecode), não a
  seção nativa v3 (Cranelift) do S0 — ver `nebforge/STATUS.md`.
- Verificado em Windows x86_64. Os caminhos Unix (`.sh`, executável
  sem extensão) foram escritos por simetria e **não** executados
  ainda; relate problemas ao rodar.
