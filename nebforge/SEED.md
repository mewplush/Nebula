# nebforge — seed versionado (Stage 8.7)

Registro do compilador-semente (S0) usado para bootstrap do nebforge.
Atualize este arquivo a cada mudança no S0 que altere o bytecode/IR.

## S0 atual

- **Versão:** rustneb Stage 8.6 (branch `nebforge` acompanha; o código
  Rust vive no mesmo repositório, `src/` + `nebrt/`).
- **Commit de referência:** ver `git log -1 --format=%H` no momento do
  build; o hash SHA256 do executável construído é registrado abaixo.
- **Toolchain:** `cargo build --release` (Rust estável; sem toolchain
  pinada — reproduza com a sua versão e compare hashes, diferenças de
  compilador podem mudar bytes do binário, mas NÃO o bytecode/payload).

## Hashes registrados (Windows x86_64, release)

| Artefato | SHA256 |
|---|---|
| `neb.exe` (S0) | `B0832007D8CFA513E177737459E7BE8BC7254E9D093EDAAA43639DD652B8CB6C` |
| S2 == S3 (ponto fixo, `runprog.neb`) | `420764D6D7140174A54C39127C53DCB031F26BFB8F6CAB2B88A051FF769AB208` |

> Os hashes variam com a máquina/toolchain (caminhos embutidos, etc.).
> O que **deve** ser idêntico entre máquinas é o **payload** (bytecode
> NEBVM1 + cabeçalho), não o .exe inteiro.

## Procedimento de auditoria (trusting-trust)

1. Reconstrua o S0 a partir do fonte Rust em ambiente limpo:
   `cargo build --release`.
2. Rode `scripts/bootstrap.ps1` (ou `.sh`): ele produz S1, S2, S3 e
   falha se S2 != S3.
3. Compare o payload de S2/S3 com o registrado acima (extraia a partir
   da última ocorrência de `\0NEBULA_EXE_PAYLOAD_V2\0\n`).
4. Para uma verificação independente (defesa contra backdoor no S0):
   compile os fontes Rust com um compilador diferente (outra versão
   do rustc ou clang via `RUSTFLAGS`) e repita o bootstrap; os
   payloads devem continuar idênticos.

## Limitações conhecidas

- O stub dos .exe gerados é o próprio `neb.exe`; auditar o stub exige
  auditar o Rust (fora do escopo do nebforge).
- O backend nativo (Cranelift) **não** é reproduzido pelo nebforge:
  `--build-native` emite o payload de bytecode (v2), funcionalmente
  idêntico, mas o .exe não contém a seção nativa v3 do S0.
