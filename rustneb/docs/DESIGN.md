# Design de escrita em Nebula

A convenção — **normativa** — de como escrever programas e bibliotecas
em Nebula: para o código parecer nativo, não traduzido de outra
linguagem. Vale para `stdlib/`, exemplos e projetos. Este é o único
guia de estilo do projeto (absorve o antigo `STYLE.md`); documentos de
estágio encerrados foram removidos desta pasta e vivem no histórico
do git. Nomes e mensagens de erro públicos são sempre em português.

## 1. A ideia central: classes utilitárias sobre núcleo pequeno

Bibliotecas são **classes** (quase sempre utilitárias, com métodos
estáticos) sobre um núcleo mínimo de nativos:

```nebula
importar Texto de texto
falar(Texto.maiusculo("nebula") + Texto.preencher("oi", 5))
```

- Globais nativos (`ler_arquivo`, `dividir`, `piso`...) são o **núcleo**
  e continuam existindo para compatibilidade/infraestrutura — código
  novo de biblioteca e de usuário-prefere a classe.
- O núcleo em Nebula é a camada pública: implemente em Nebula tudo o
  que for algoritmo puro sobre valores da linguagem; nativo só para
  I/O, sistema, relógio, formato binário ou onde Nebula não alcança
  (operador novo, objeto opaco, crate auditada).
- Objetos com estado são classes normais (`Pilha`, `Janela`,
  `Gerador`) com métodos que devolvem `esse` encadeável quando fazem
  sentido (`janela.limpar(cor).desenhar_texto(...)`).
- **Nota do autor (diretriz de design):** priorizar classes para as
  bibliotecas — em vez de globais soltos (`ler_arquivo`), a API pública
  é a classe utilitária (`Arquivo.ler(...)`), com métodos estáticos.
  Vale para nativos e para código Nebula; tender a implementar **mais
  em Nebula** que em Rust, porque a stdlib em Nebula é o benchmark das
  capacidades da própria linguagem. Se precisar de `unsafe` em Rust,
  só atrás da ABI de objetos opacos (`Value::NativeObject` em
  `nebrt/src/value.rs`); nada de recurso que só o interpretador
  entenda — tudo da stdlib compila no nebforge (S0==S2==S3).

## 2. Nomes

- Português, sempre, nas APIs públicas; `snake_case` em funções e
  variáveis, `PascalCase` em classes/tipos, `MAIUSCULAS` em constantes.
- Identificadores novos **sem acento** (`comeca_com`, `area_circulo`),
  inclusive parâmetros (`antes`, `alvo`, `final`) — e nunca usar
  palavra-chave como nome: `de`, `fim`, `e`, `ou`, `comparar`,
  `parar`, `outro`, `super` são reservados (use `alvo` para "other").
- Verbos no infinitivo para ações (`ler`, `somar`, `preencher`);
  predicados com nome seco (`existe`, `tem`, `contem`, `vazio`);
  propriedades com nome (`tamanho`, `largura`, `nome`).
- Arquivo = módulo: `stdlib/<nome>.neb` define a classe `<Nome>`
  (ex.: `texto.neb` → `Texto`). Um módulo por arquivo.
- Aliases (`len`, `str`, `pop`, `ord`, `chr`, `mostrar`, `raiz`) existem
  por compatibilidade e ficam; alias **novo** só com justificativa
  escrita na doc da função (custo: completion/LSP duplicados).

## 3. Formatação e estrutura

- Dois espaços de indentação, `{` não existe — blocos se fecham com
  `fim`. Rode `neb fmt` no arquivo antes de commitar; o formatador é
  a referência (ele preserva comportamento e é idempotente).
- Imports no topo, em uma linha por módulo.
- Uma ideia por função; corpos curtos e diretos. Sem flags booleanas
  posicionais ambíguas — prefira funções separadas quando o significado
  não saltar aos olhos.
- **Ordem de argumentos:** sujeito primeiro — método: receptor implícito
  (`lista.ordenar(cmp)` = `ordenar(lista, cmp)`); função global:
  `remover(lista, valor)`, `juntar(partes, separador)`,
  `escrever_arquivo(caminho, conteudo)`. Opções por último, sempre com
  valor padrão (`ordenar(lista, comparador = nulo)`). Índices 0-based,
  negativos do fim; intervalos `[inicio, fim)`, `fim` omitido = até o fim
  (como `subtexto`/`fatiar`).
- **Iteração e funções de ordem superior:** todo iterável da stdlib
  funciona em `para cada x em coleção` (lista → elementos; texto →
  caracteres; dicionário → chaves); objeto opaco novo declara o que a
  iteração entrega. Função passada como argumento vai **por último**
  nas globais (`mapear(lista, f)`) e como único argumento nas de método
  (`lista.mapear(f)`). As formas **globais/estáticas** devolvem lista
  nova sem mutar a entrada (`mapear(l, f)`, `Colecoes.filtrar(l, f)`,
  `ordenar(l)`); as formas **com ponto** que transformam a lista
  (`l.mapear(f)`, `l.filtrar(f)`, `l.ordenar()`, `l.inverter()`) **mutam
  o receptor e o devolvem** (para uso como comando e encadeamento) —
  é o que o usuário espera de um método chamado sem atribuição.

```nebula
# antes (ruim)
funcao f(a, b, ok)
  se ok então
    retornar a
  senão
    retornar b
  fim
fim

# depois (explícito)
funcao com_padrao(a, b) => a
funcao alternativa(a, b) => b
```

## 4. Tipos nas assinaturas

Anote parâmetros e retorno das funções públicas, mesmo que o runtime
nem sempre confira — o linter usa para NEB30x e o LSP mostra no hover:

```nebula
# Retorna o maior divisor comum de a e b (sempre >= 0).
estatico funcao mdc(a: inteiro, b: inteiro) -> inteiro
```

- Use `numero` quando inteiro e real são aceitos; `qualquer` só quando
  realmente qualquer valor serve (coleções genéricas).
- Opcional é `tipo?` (= `tipo ou nulo`): `gerador: Gerador? = nulo`.
  Ausência de valor **é** `nulo` — não há tipo opcional na linguagem:
  parâmetro omitido ⇒ padrão documentado na assinatura (nunca `nulo`
  disfarçado de "use o padrão" sem documentar); retorno "pode não haver
  valor" ⇒ `nulo` ou o `-1` tradicional de busca. Não crie um terceiro
  padrão; recuperar de erro é `tentar`/`capturar`, e a lib `erros` só
  nomeia tipos e converte.
- Retorno de construtor não se anota.
- Honestidade de anotação: o runtime só verifica `inteiro` em parâmetros
  hoje — não documente checagem que não existe.

## 5. Doc-comments (a "docstring" da Nebula)

Não há sintaxe de docstring. Um bloco de comentários `#` **imediatamente
acima** da definição vira a documentação exibida no hover/completion:

```nebula
# Calcula a área do círculo para um raio dado.
# Erro de Valor se o raio for negativo.
estatico funcao area_circulo(r: numero) -> real
```

- Escreva a doc em português, 1–3 linhas: o que faz, formato do
  retorno e quando dá erro.
- Doc de arquivo (cabeçalho `# neblib X.Y — ...`) vira a doc do
  primeiro item — mantenha-a curta e atualizada.
- Para **nativos** (funções globais em Rust), a doc mora no registro
  único `native_specs()` em `nebrt/src/builtins.rs` (nome, assinatura
  com nomes de parâmetros, doc PT de 1–3 linhas, `desde`): é a fonte
  que alimenta hover **e** completion — nada de lista escrita à mão
  em vários lugares do LSP. `docs/BUILTINS.md` é gerado desse registro.
- Exemplos na doc devem ser executáveis como teste
  (`tests/test_stdlib_*.neb`).
- Comentários explicativos no corpo são bem-vindos para o *porquê*;
  o *o quê* já está na doc-comment de cima.

## 6. Erros: dois canais, nunca misturar

- **Uso errado pelo chamador** (tipo/aridade): erro imediato com
  mensagem padrão `"<fn>() espera <tipo> no argumento <n>"` ou
  `"<fn>() espera <k> argumento(s), recebeu <m>"`, na posição da
  chamada — os nativos já fazem isso com os helpers `a_str/a_int/...`;
  em Nebula, use `conferir` com o tipo certo. Nunca `nulo` silencioso.
- **Falha de operação** (arquivo, parse, domínio): `levantar`/`conferir`
  com tipo nomeado — `Erro de Arquivo`, `Erro de Valor`,
  `Erro de Tipo`, `Erro de Índice`, `Erro de Conversão`,
  `Erro de Tempo`, `Erro de Processo`. Tipos novos são **adição**, não
  renomeação: falha antiga continua capturável pelo nome anterior. O
  dict do `capturar` mantém as 5 chaves atuais; chave extra (ex.:
  `caminho`) só quando há o dado, sem quebrar quem lê as 5.
- Busca que "normalmente pode falhar" **não é erro**: devolva `-1`
  (`encontrar`, `procurar`), `falso` (`contem`/`tem`) ou `nulo`
  documentado (`regex_buscar`, `ler_linha`). Documente na doc-comment
  qual canal cada função usa.

```nebula
conferir denominador != 0 usando "Erro de Valor" detalhes "Fracao: denominador não pode ser zero"
```

## 7. `esse`, herança e estáticos

- Método sem `esse` na lista é **estático** (chamado na classe);
  com `esse`, é de instância. A palavra-chave `estático` explicita a
  intenção e é erro se vier com `esse` ou fora de classe — prefira-a
  em métodos utilitários.
- `esse.campo = x` em método cria/atualiza o atributo normalmente;
  campos `declarar` no corpo da classe são defaults da instância
  (sem valor = `nulo`).
- Construtor se chama `construtor` (legado: `principal`). Herança é
  única, via `classe B extende A`; `super.metodo()` delega.
- Não há sobrecarga de operadores para classes Nebula: exponha métodos
  nomeados (`somar`, `multiplicar`, `igual_a`, `texto`) em vez de
  esperar `a + b` polimórfico.

## 8. Módulos e dependências

- Forma canônica de import com nomes: `de <modulo> importar <nomes>`
  (módulo primeiro — facilita o completion do LSP). A forma antiga
  `importar <nomes> de <modulo>` continua aceita pelo parser; o
  `neb fmt` sempre emite a canônica. Namespace segue
  `importar <modulo> [como apelido]`.
- Importar **não executa** código solto: módulo só tem definições e
  `declarar` puros (literais, listas/dicts de literais, lambdas).
  Nada de I/O ou computação na carga.
- `_nome` é privado (não exporta, não importa de fora).
- Dependências só para tiers menores/iguais (std: Tier 1 texto/
  matemática/coleções/valores/erros/bytes → Tier 2 es/arquivo/caminho/
  diretório/sistema/processo/tempo/aleatório → Tier 3 log/cli/bench/
  diff → Tier 4 regex/url/hash/csv/json/toml/compressão/serialização →
  matrizd/janela/jogo/gui). Sem ciclos.
- Tamanho de programa: importe só o módulo que usa; o bytecode embute
  os módulos alcançados.
- **Versão e estabilidade:** cabeçalho `# neblib X.Y` em cada arquivo de
  stdlib; função nova ganha `desde X.Y`. Renomear/remover nome público
  quebra compatibilidade: manter alias depreciado por ≥ 1 minor,
  marcado `depreciado em favor de f()` na doc; remoção só em major.
  Mudança de semântica em função existente exige entrada em
  `stdlib/STATUS.md` (bugs/diferenças) **antes** do merge, com teste novo.
- O desenho da fronteira nativo×Nebula (ABI de objetos opacos, erros
  tipados, registro de specs) vive em [NATIVE_MODULES.md](NATIVE_MODULES.md).

## 9. Semânticas que você não pode "corrigir" por engano

Registradas para não serem reintroduzidas como "bugfix":

- Overflow de `i64` é **erro** (`Estouro de inteiro`), nunca wrap.
  Não simule `u64` somando em `i64` perto do limite.
- `e`/`ou` retornam operandos; `inteiro/real` são tipos distintos e
  `inteiro / inteiro` vira real.
- Texto indexa/itera por **caractere Unicode**; `tamanho(texto)` conta
  caracteres. Índices negativos contam do fim (listas e texto).
- Importar não executa o módulo; campos de classe são `HashMap`
  (ordem de iteração de instância não é a de declaração — para ordem,
  use `MapaOrdenado`).
- Erro capturado é dict `{mensagem, tipo, arquivo, linha, coluna}`.
- Parâmetro variadic `...nome: Tipo` (sempre o último, sem padrão) é
  codificado como prefixo `...` no tipo anotado e coletado em lista
  pelo binding de cada motor; construtores de coleções da stdlib
  aceitam `...itens` com desempacotamento de lista única por
  compatibilidade.
- Quebras de linha são ignoradas **dentro** de `(...)`, `[...]` e
  `{...}` (chamadas multi-linha com trailing comma valem); fora de
  delimitadores, a quebra encerra o comando/expressão.
- `tupla[T, ...]` é anotação sobre `lista` (o valor é lista: `tipo()`
  devolve `"lista"`); o literal `(a, b)` desaçucara para `[a, b]` e
  `a, b = expr` desempacota via temporário avaliado uma vez (idem
  `declarar a, b = expr` com inicializador único no último).
  `+=`/`-=`/`*=`/`/=`/`%=` e `++`/`--` (pré/pós) são açúcar
  statement-level desaçucarado no parser — sem nó próprio na AST;
  o `neb fmt` imprime a forma longa (`x = x + 1`), exceto o
  desempacotamento, que ele reconhece e volta a emitir curto.

## 10. Testes e exemplos

- Toda função pública nova ganha caso em `tests/test_stdlib_*.neb`
  (golden `.out` nos três motores: interpretador `--interp`, VM
  `--backend vm`, nativo padrão).
- Exemplos de `exemplos/` e `projetos/` devem rodar com `neb run`;
  programas com janela devem ter modo `--teste` quando a lógica
  puder ser exercitada sem tela (foi o caso de
  `projetos/fisica2d.neb` e `projetos/wordle.neb`).
- Nada de teste que dependa de rede, hora atual impressa ou caminhos
  absolutos da máquina de quem escreveu.

## 11. A `função principal()`
- Embora não obrigatória, para arquivos `.exe` que serão construidos, recomenda-se a utilização de uma `função principal()` que é chamada automaticamente quando se inicia o `.exe`.

```nebula
  função principal()
    falar("Olá, Nebula!")
  fim
```