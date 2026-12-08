# Auditoria da biblioteca padrão (Stage 10.0)

Inventário verificado no código em 2026-12-08. Referências:
rustneb (`nebrt/src/builtins.rs`, `nebrt/src/ops.rs`, `src/interpreter.rs`,
`src/ir.rs`, `src/native.rs`, `src/lib.rs`, `tests/`), pyneb
(`src/nebula/runtime.py`, `builtin_functions.py`, `values.py`,
`src/stdlib/*.neb|*.modneb`, `README.md` §13).

## 1. O que o rustneb já tem

Não existe pasta `stdlib/` no rustneb. O que existe hoje:

### 1.1 Funções globais nativas (`install_builtins_into`, 63 nomes)

Instaladas em todo programa, nos três motores (interpretador, IR/VM e
nativo chamam os mesmos `Value::Native`), via `builtins_globals()`
(`src/ir.rs`) e `Env::new` (`src/interpreter.rs`).

| Grupo | Nomes |
|---|---|
| Saída/entrada | `falar`, `mostrar`, `entrada`, `escrever_erro` |
| Tipos/conversão | `tipo`, `tamanho`, `len`, `inteiro`, `numero`, `real`, `texto`, `str` |
| Texto | `dividir`/`picotar`, `juntar`, `limpar`, `substituir`, `começa_com`/`comeca_com`, `termina_com`, `encontrar`, `subtexto`, `codigo_char`/`ord`, `caractere`/`chr`, `maiusculo`, `minusculo`, `formatar` |
| Números | `piso`, `teto`, `arredondar`, `absoluto`, `raiz_quadrada`/`raiz`, `bit_e`, `bit_ou`, `bit_ou_exclusivo`, `deslocar_esquerda`, `deslocar_direita`, `faixa` |
| Listas | `ordenar`, `fatiar`, `estourar`/`pop`, `inserir`, `remover`, `inverter`, `contem` |
| Dicionários | `chaves`, `valores`, `apagar` |
| Arquivos | `ler_arquivo`, `escrever_arquivo`, `arquivo_existe`, `ler_bytes`, `escrever_bytes`, `listar_diretorio` |
| Processo | `argumentos`, `variavel_ambiente`/`ambiente`, `diretorio_atual`, `sair` |

Sinais de API em duplicidade (manter por compatibilidade, ver STYLE.md):
`falar`=`mostrar` (saída), `texto`=`str`, `tamanho`=`len`,
`dividir`=`picotar`, `estourar`=`pop`, `raiz`=`raiz_quadrada`,
`ord`=`codigo_char`, `chr`=`caractere`, `ambiente`=`variavel_ambiente`.

### 1.2 Métodos (`member_get_value` em `nebrt/src/ops.rs`)

- **lista**: `tamanho` (callable), `colocar`/`adicionar`/`empurrar`,
  `ordenar`, `inverter`, `fatiar`, `estourar`/`pop`, `inserir`,
  `remover` (bool), `procurar`, `contem`, `juntar`.
  `map`/`mapear` e `filtrar`/`filter` **não** são membros em
  `ops.rs`: são casos especiais de lowering (`MapCall` na IR; espelhado
  em `nebforge/lowering.neb`). `todos`/`algum`/`reduzir`/`agrupar`
  **não existem**.
- **texto (string)**: `tamanho` (valor, não callable), `maiusculo`,
  `minusculo`, `limpar`, `dividir`/`picotar`, `substituir`,
  `começa_com`/`comeca_com`, `termina_com`, `encontrar`,
  `subtexto`/`fatiar`, `repetir`.
- **dicionário**: chave via `d["chave"]` **e** via `d.chave`;
  métodos `chaves`, `valores`, `tem`, `apagar`/`remover`, `limpar`,
  `tamanho` (valor). **`itens` não existe.**
- Iteração (`para cada`): lista→elementos, texto→caracteres (strings de
  1 caractere), dicionário→chaves (snapshot via `IterInit`).

### 1.3 Semântica registrada (não mudar silenciosamente)

- Inteiros `i64` com estouro ⇒ erro `Estouro de inteiro`;
  `inteiro/float` são tipos distintos; `inteiro(x)` trunca float;
  `int/int` ⇒ float; real integral imprime sem `.0` (`5.0`→`5`).
- Texto indexa por caractere Unicode (escalar), negativos do fim;
  `tamanho(texto)` conta caracteres.
- `e`/`ou` retornam operandos; `capturar erro` liga dict
  `{mensagem, tipo, arquivo, linha, coluna}`.
- Anotações: só `inteiro` é verificada em runtime (Stage 6);
  demais são ignoradas em runtime (lint confere literais).
  Não há `tupla` nem `mesa` (set). Uniões `a ou b` e o açúcar `a?`
  (= `a ou nulo`) nas anotações foram adicionados em 2026-12-08 (ver
  `LSP_DIFFERENCES.md`).
- Classes: campos em `HashMap` (sem ordem), métodos em
  `methods`/`ir_methods`/`native_methods`; construtor é
  `construtor` ou `principal`. **Não há sobrecarga de operadores**
  para instâncias de classes Nebula em nenhum motor.
- Importar **não executa** o módulo: filtra só definições
  (funções/classes/enums/imports + `declarar` puros) e executa esse
  recorte num ambiente filho; nomes `_` são privados.

### 1.4 Busca de módulos (`locate_module`)

Ordem atual (todos os motores + `nebanalysis`): pasta do arquivo
atual → `.` → `$NEB_STDLIB` → `<dir do neb>/stdlib`; extensões
`.neb` depois `.modneb` em cada pasta. O bytecode embute os módulos
descobertos em tempo de compilação (`compile_module_list`); o
`nebforge` espelha a descoberta em `nebforge/loader.neb`.

## 2. O que o pyneb tem (referência de nomes)

### 2.1 Globais (`runtime.py` + `prelude.neb` injetado)

Nativos: `falar`, `pegar(lista, índice)`, `perguntar(prompt="")`,
`input_int(prompt)`, `extender`, `int` (registrado como `número`),
`raiz`, `cubo`, `quadrado`, `str`, `len`, `é_string`, `é_número`,
`picotar`, `lista` (predicado), `func` (predicado), `procurar`,
`colocar`, `estourar`, `limpar`, `tipo`, `fatiar`, `aleatório(a, b)`,
`ler_arquivo`, `escrever_arquivo`, `executar` (shell, timeout 30s),
`eval`, `python`, `update`, `esperar(segundos=1)`, `pode_executar`,
`numerais(n)`, `bomba_nuclear_universal` (sair).

Prelúdio em Nebula (global): `máximo`, `mínimo`, `absoluto`, `par`,
`ímpar`, `limitar`, `soma_lista`, `intervalo(inicio, fim, passo=1)`.

### 2.2 Métodos por tipo (prefixados no pyneb)

- **lista**: `mudar`, `procurar`, `colocar`, `estourar`, `extender`,
  `invertida`, `map`, `filtrar`, `reduzir`, `ordenar` (comparador ou
  nulo), `agrupar`, `todos`, `algum`, `tamanho` (qualquer tipo).
- **dicionário**: `extender`, `mudar`, `chaves`, `valores`, `itens`,
  mais a global `update(obj, other)`.
- **texto**: `picotar` (split sem argumento!), `limpar` (**retorna
  lista** — quirk), `fatiar` (**retorna lista de caracteres** —
  quirk), `minúsculo`, `maiúsculo`, `começa_com`, `termina_com`.
- **Operadores polimórficos** por tipo em `values.py`: número único
  (int/float unificados), `lista + x` **anexa um elemento** (quirk:
  rustneb concatena listas), `texto * n`, tuplas, mesas (sets),
  instâncias com sobrecarga por nomes PT (`somar`, `subtrair`,
  `multiplicar`, `dividir`, `resto`, `potência`, `menor_que`,
  `maior_que`, `menor_ou_igual`, `maior_ou_igual`, `igual_a`, `texto`).

### 2.3 Módulos em Nebula (`src/stdlib/`)

- `matematica.modneb`: `PI`, `E`, `fatorial`, `potencia`, `mdc`,
  `mmc`, `fibonacci`, `área_círculo`, `_auxiliar` (privada).
- `listas.modneb`: `somar`, `maior`, `menor`, `inverter_lista`.
- Busca do pyneb: `modules/*.modneb` → `stdlib/*.modneb` →
  pasta do arquivo `.neb` → cwd → pai da instalação `.neb`.
  O pyneb **executa** o módulo por inteiro (com cache), ao contrário
  do rustneb.

## 3. Lacunas por tier do Stage 10

### Tier 1 (10.1)

| Lib. | Já existe (rustneb) | Falta |
|---|---|---|
| `texto` | dividir/juntar/limpar/substituir/começa_com/termina_com/encontrar/subtexto/codigo_char/caractere/maiusculo/minusculo/formatar (globais+ métodos) | preenchimento (`preencher`), `repetir` global, construtor de texto (builder), fatiar por intervalos nomeados, testes Unicode extensos. `itens`/predicados no lugar (`é_string` etc.) |
| `matematica` | piso/teto/arredondar/absoluto/raiz_quadrada/bit_*/deslocar_*, `^` | trig, log/exp, constantes `PI`/`E`, `mdc`/`mmc`/`fatorial`/`fibonacci`, aritmética com checagem explícita (`somar_seguro` etc.), `potencia` |
| `colecoes` | ordenar/fatiar/inserir/remover/inverter/contem/procurar/estourar/colocar (globais+métodos) | `mapear`/`filtrar`/`reduzir` uniformes, `zip`, `unico`, conjunto, deque, pilha, fila de prioridade, mapa ordenado como tipo, `todos`/`algum`/`agrupar`, `ordenar` com comparador |
| `erros` | dict de erro do `capturar`; `levantar` | tipos de erro nomeáveis, encadeamento, helpers resultado/opcional |
| `bytes` | `ler_bytes`/`escrever_bytes` (lista de inteiros 0–255) | buffer eficiente, hex, base64, leitura/escrita endian |

Divergências pyneb→rustneb a **não** copiar (documentadas, manter o
rustneb): `limpar`/`fatiar` de texto retornando lista; `lista+x`
anexando; `int(3.9)`; `falar` retornando o valor. Ver
`docs/LSP_DIFFERENCES.md` e admissões em 9.3.

### Tier 2 (10.2)

| Lib. | Já existe | Falta |
|---|---|---|
| `es` | `falar`/`mostrar` (stdout), `escrever_erro` (stderr sem \n), `entrada` (stdin, sem prompt) | leitura com prompt (`perguntar`), buffer de entrada, iteração por linhas, cor com fallback seguro |
| `arquivo` | ler/escrever texto e bytes, `arquivo_existe` | criar/remover/renomear, glob, escrita append, metadados |
| `caminho` | — (só concatenação manual) | juntar/dir/base/extensão, absoluto/relativo |
| `diretorio` | `listar_diretorio` (nomes ordenados) | caminhada recursiva, criar/remover, glob |
| `sistema` | `argumentos`, `variavel_ambiente`/`ambiente`, `diretorio_atual`, `sair` | SO/arquitetura, código de saída capturável, definir env |
| `processo` | — (`sair` só encerra) | spawn, capturar saída, pipes, timeout — **desenho de segurança necessário** (pyneb tem shell arbitrário: não portar sem decisão) |
| `tempo` | — | relógio monotônico, timestamps, `esperar`/dormir, formatar datas |
| `aleatorio` | — | PRNG com semente, aleatório do SO, embaralhar/escolher, UUID |

### Tier 3 (10.3) — ferramentas de desenvolvedor

- `teste`: hoje é o runner Rust (`neb test`, `run_tests_in_dir` em
  `lib.rs`), não uma biblioteca Nebula.
- `log`, `cli`, `diff`, `bench`: não existem.
  `formatar` (strings) não é `cli`. O driver do nebforge usa parsing
  manual de flags em `nebforge/driver.neb`.

### Tier 4 (10.4) — formatos

- `json`: **não existe** como biblioteca da linguagem (só
  `serde_json` interno do LSP/check).
- `toml`, `csv`, `regex`, `url`, `hash`, `compressao`,
  `serializacao`: não existem. Nenhuma dependência nova foi adicionada
  ainda para estes fins.

## 4. Estado atual da interface nativa (base p/ o desenho)

- Registro: `install_builtins_into`/`install_stdlib_into` gravam
  `Value::Native(Rc<dyn Fn(Vec<Value>) -> Result<Value,String>>)` no
  ambiente global. **Sem metadados**: nome/assinatura/doc não são
  guardados junto da função.
- Despacho: os 3 motores chamam `Value::Native` diretamente
  (`interpreter.rs::call_value`, `ir.rs::call_value_ir`,
  `native.rs::dispatch_value`); erros `String` viram
  `NebError::runtime` na posição da chamada. `Value::IRClosure`/
  `Func` são rejeitados no backend nativo.
- FFI (para o código Cranelift gerado): `RuntimeTable` v3 com ordem
  fixa de campos, `TValue` de 16 bytes (tags 0–11, heap ⇒ `Box<Value>`,
  ownership documentada), `rt_call` executa nativas aqui e delega o
  resto ao gancho `HOST_CALL` (thread-local) registrado pelo host.
  Erros/posição correntes também vivem em thread-locals.
- **Não há** objeto opaco nativo: `member_get_value`/`binop_values`/
  indexação/iteração só conhecem os tipos da linguagem; instâncias
  não têm sobrecarga de operadores.
- LSP mantém listas de builtins **duplicadas à mão** em três lugares
  (`resolver.rs::BUILTIN_NAMES`, `nebanalysis/src/lint.rs::BUILTINS`,
  `nebanalysis/src/server.rs::BUILTIN_NAMES_LSP` + membros), sem
  assinaturas/docs — completar/hover de stdlib hoje é só o nome.

## 5. Dependências Rust atuais

Workspace: `rustneb` (bin `neb`), `nebrt`, `nebanalysis`.
Externas: `cranelift*`, `target-lexicon` (backend nativo),
`serde_json` (+ `itoa`, `memchr`, `serde_core`, `zmij`) no LSP.
Nenhuma crate de rede/compressão/hash/regex presente.
