# Guia de estilo da biblioteca padrão (Stage 10.0)

Regras para toda função/módulo novo da stdlib. Nomes e mensagens de erro
públicos em português. Base: código atual do rustneb (`nebrt/src/builtins.rs`,
`nebrt/src/ops.rs`) e divergências documentadas em `LSP_DIFFERENCES.md`.
Decisões em aberto estão marcadas **Q** — não implementar até aprovar.

## 1. Nomes

- Funções/variáveis: `snake_case` em português, sem acentos nos
  identificadores **novos** (`comeca_com`, não `começa_com` — o rustneb já
  expõe os dois como alias; manter compatibilidade, mas não criar acento novo).
  Constantes: `MAIUSCULO_SNAKE` (`PI`, `E`). Classes/tipos: `PascalCase`
  em português. Módulos: uma palavra ou `snake_case`, minúsculas
  (`matematica`, `endereco` — nunca `URLUtils`).
- Verbos em infinitivo para ações (`ler_arquivo`, `ordenar`, `preencher`);
  predicados com prefixo de pergunta quando retornam booleano sem efeito
  colateral óbvio (`arquivo_existe`, `tem`) — mas o padrão dominante hoje é
  nome curto (`contem` é método; global é `contem(lista, valor)`).
  **Q1:** novos predicados usam `é_` (`é_número` do pyneb) ou nome seco?
  Proposta: nome seco + retorno booleano documentado; `é_*` só como alias
  de compatibilidade se um dia entrar.
- Aliases existentes (`len`, `str`, `pop`, `ord`, `chr`, `mostrar`, `raiz`)
  são mantidos para compatibilidade; todo alias novo precisa de justificativa
  escrita na doc da função (custo: completion/LSP duplicados).

## 2. Ordem de argumentos

- Método: receptor implícito primeiro (`lista.ordenar(cmp)` =
  `ordenar(lista, cmp)`).
- Função global: **sujeito primeiro**, resto em ordem natural de leitura:
  `remover(lista, valor)`, `juntar(partes, separador)`, `subtexto(s, ini, fim)`,
  `escrever_arquivo(caminho, conteudo)`.
- Opções por último e com valor padrão (`ordenar(lista, comparador = nulo)`),
  nunca flags booleanas posicionais ambíguas — se precisar de modo, prefira
  funções separadas ou um parâmetro inteiro/enum documentado. **Q2:** Nebula
  não tem argumentos nomeados hoje; confirmar que seguimos só posicionais.
- Índices seguem a semântica da linguagem: 0-based, negativos = a partir do
  fim (como indexação de texto/lista). Intervalos: `[inicio, fim)` com
  `fim` omitido = até o fim, espelhando `subtexto`/`fatiar` atuais.

## 3. Erros e tipos de erro

Dois canais, sem misturar:

1. **Erro de programação do chamador** (tipo/aridade errados): erro de
   runtime imediato, mensagem padrão
   `"<fn>() espera <tipo> no argumento <n>"` /
   `"<fn>() espera <k> argumento(s), recebeu <m>"`, na posição da chamada
   (os três motores já anexam file/pos). Nunca retornar `nulo` silencioso.
2. **Falha de operação** (arquivo inexistente, divisão por zero, parse
   inválido): `levantar` com **tipo nomeado**. Taxonomia inicial proposta
   (strings PT, campo `tipo` do dict do `capturar`):
   `Erro de Arquivo`, `Erro de Valor`, `Erro de Tipo`, `Erro de Índice`,
   `Erro de Conversão`, `Erro de Tempo`, `Erro de Processo`.
   Compatibilidade: falhas que hoje são `Erro em Tempo de Execução`
   genéricas continuam capturáveis pelo nome antigo; tipos novos são
   adição, não renomeação. O dict entregue ao `capturar` mantém as 5 chaves
   atuais (`mensagem`, `tipo`, `arquivo`, `linha`, `coluna`); chaves extras
   (ex.: `caminho`) só quando há dado, sem quebrar quem lê as 5.
   `conferir cond detalhes "msg" usando "Tipo"` é a forma idiomática de
   levantar de dentro da stdlib em Nebula.

Valores de retorno que falham "normalmente" (busca não achou, chave ausente)
**não** são erro: `encontrar` → `-1`, `procurar` → `-1`, operações `tem` →
booleano. Regra: documentar no docstring qual dos dois canais cada função usa.

## 4. Valores opcionais

Não há tipo opcional na linguagem: ausência é `nulo`. Convenções:
- Parâmetro omitido ⇒ valor padrão documentado na assinatura (não `nulo`
  disfarçado de "use o padrão" sem documentar).
- Retorno "pode não haver valor" ⇒ `nulo` (ex.: `chaves(d).get` futuro,
  `procurar` usa `-1` por tradição — não criar um terceiro padrão).
- **Q3:** vale um helper `opcional(valor, padrao)` / resultado em tupla
  `(sucesso, valor)` da lib `erros` (10.1)? Proposta: `tentar` explícito com
  `capturar` continua sendo o mecanismo; `erros` só nomeia tipos e converte.

## 5. Iteração

- Todo iterável da stdlib funciona em `para cada x em coleção` (lista →
  elementos; texto → caracteres de 1 caractere; dicionário → chaves, como
  hoje). Objetos opacos novos devem declarar o que a iteração entrega.
- Funções que consomem função (mapear/filtrar/reduzir futuros) recebem a
  função como **último** argumento nas globais e como o único nas de método:
  `lista.mapear(f)`, e devolvem lista nova (sem mutar a entrada), salvo
  nomes de mutação óbvia (`ordenar` hoje devolve lista nova na global e
  ??? no método — ver auditoria; padronizar: método muta quando o nome não
  sugere cópia... **Q4:** decidir `ordenar` método muta ou copia; proposta:
  método muta e retorna `nulo`, global devolve cópia ordenada — mas isso
  diverge do atual, exige teste de compatibilidade antes).

## 6. Módulos: nomes, arquivos e layout

- Um módulo = um arquivo `rustneb/stdlib/<nome>.neb` (Nebula) ou registro
  nativo em `nebrt` (ver `NATIVE_MODULES.md`). Nome do arquivo = nome do
  módulo; sem subpastas no Tier 1–2.
- Importar **não executa** código solto (semântica atual nos 3 motores):
  módulo só pode ter definições + `declarar` puros avaliáveis
  (`expressão sem efeitos` — literais, listas/dicts de literais, lambdas).
  Nada de `falar`/`escrever_arquivo` no corpo do módulo.
- Públicos = sem `_` inicial; privados com `_`. Nada de re-exportar
  built-ins com outro nome sem documentar.
- Dependências entre módulos da stdlib só para tiers **menores ou iguais**,
  sem ciclos (ver `stdlib/STATUS.md` — ordem de tiers é a ordem de
  dependência; CI deve falhar se um arquivo de tier N importar tier > N).

## 7. Divisão nativo × Nebula

- **Nebula** (`.neb` em `stdlib/`): tudo que é algoritmo puro sobre valores
  da linguagem (primas em `matematica`, `mapear`/`zip` em `colecoes`...).
  Deve compilar no nebforge (S0==S2==S3) — nada de recurso que só o
  interpretador entenda.
- **Nativo** (Rust em `nebrt`): I/O, SO, relógio, aleatoriedade, formato
  binário, qualquer coisa com crate externa auditada. Se precisa de
  `unsafe`, só atrás da ABI documentada em `NATIVE_MODULES.md`.
- Híbrido típico: núcleo nativo mínimo + invólucro Nebula com a API pública
  (ex.: `bytes` nativo expõe buffer; hex/base64 em Nebula sobre ele).

## 8. Anotações e documentação

- Toda função pública (globais, métodos e membros de tipos) entra no
  registro único de metadados (ver `NATIVE_MODULES.md` §3): nome,
  assinatura com nomes de parâmetros, doc em markdown PT de 1–3 linhas,
  versão `desde`. Isso alimenta completion **e** hover — lista escrita à mão
  em três lugares do LSP está proibida a partir do 10.1.
- Anotações de tipo em código de exemplo usam a grafia que o linter aceita;
  runtime só verifica `inteiro` hoje — não documentar checagem que não existe.
- Exemplos na doc devem ser executáveis como teste (`tests/test_stdlib_*.neb`).

## 9. Versionamento e estabilidade

- Versão da linguagem/lib: `neblib X.Y` no cabeçalho de cada arquivo de
  stdlib; função nova ganha `desde X.Y`. Renomear/remover nome público =
  quebrar compatibilidade: manter alias depreciado por ≥1 minor e marcar
  `depreciado em favor de f()` na doc — remoção só em major.
- Mudança de semântica em função existente exige entrada em
  `stdlib/STATUS.md` (bugs/diferenças) **antes** do merge, com teste novo.

# 10. Author Comments
- Priorizar grandemente a utilização de classes para criação dessas livrarias,
  para isso, precisamos de Static Classes and Methods. Por exemplo, ao invés de `ler_arquivo` e `escrever_arquivo`, cria-se `arquivo.ler(), arquivo.escrever()`;
  Isso gera simplicidade e organização. Isso conta para Nativos e Nebula. Tenda a querer criar mais em Nebula, pois isso serve como Benchmark das suas proprias capacidades.
- Implementação (2026-12-08): método **sem `esse` como 1º parâmetro é
  estático** — chamado na classe (`Texto.dividir(s, ",")`, `Arquivo.ler(p)`),
  nos três motores e no nebforge. Método com `esse` continua de instância;
  chamá-lo pela classe é erro em tempo de execução (mensagem clara no
  interpretador; nos demais motores, `esse` fica `nulo` e o erro aparece ao
  usar o `esse`). A palavra-chave `estático`/`estatico` existe como
  açúcar validado no parser (`estático` com `esse` ou fora de classe é
  erro de sintaxe); prefira-a nos métodos utilitários. O `neb fmt` a
  descarta (a AST não guarda a marca — a convenção carrega a semântica).
  Os globais antigos (`ler_arquivo` etc.) seguem como
  núcleo/compatibilidade; a API pública nova das bibliotecas é a classe.