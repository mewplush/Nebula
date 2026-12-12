# nebwasm — runner Nebula para WebAssembly

Expõe duas funções `wasm-bindgen` (retornam JSON em texto):

- `executar(codigo, entrada)` → `{"stdout","stderr","erro","exit"}`
- `diagnosticar(codigo)` → JSON de `rustneb::check_diagnostics_json` (ou `{"erro": …}`)

O interpretador é o `rustneb` (núcleo `nebrt`) compilado para
`wasm32-unknown-unknown`, com a stdlib Nebula **embutida** pelo `build.rs`
(todos os `.neb` de `rustneb/stdlib/` viram o bundle de módulos).

## E/S virtual no browser

No target wasm32, `nebrt::builtins` roteia a E/S para buffers
thread-local em vez do sistema:

- `falar`/`mostrar`/`escrever`/`escrever_erro` → buffers de saída
- `entrada()`/`entrada_bytes()` → bytes de entrada definidos pelo host
- `sair(n)` → erro sentinela convertido no campo `exit` do resultado
- filesystem/processos/janela → erro Nebula limpo ("indisponível no browser")
- `argumentos()` → lista vazia; `diretorio_atual()` → `"/"`
- semente de `bytes_aleatorios` estável (sem relógio/pid no wasm)

Fora do wasm32 o comportamento nativo é idêntico ao anterior.

## Build

```powershell
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
# CLI do wasm-bindgen na MESMA versão do crate (=0.2.100, fixada no Cargo.toml):
cargo install -f wasm-bindgen-cli --version 0.2.100
wasm-bindgen --target web --out-name nebwasm `
  --out-dir <destino> target\wasm32-unknown-unknown\release\nebwasm.wasm
```

Consumidor atual: Asimov Coding School (repo `asimov-coding-school`),
em `public/nebwasm/` + `scripts/build-wasm.ps1` — ver `WASM.md` lá.
