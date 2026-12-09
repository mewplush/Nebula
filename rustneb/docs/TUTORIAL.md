# Tutorial de Nebula

Um tour guiado pela linguagem, do primeiro `falar` até programas com
janela. Todos os exemplos são programas completos — salve como `ola.neb`
e rode com `neb run ola.neb` (ou `neb ola.neb`). Para gerar um `.exe`:
`neb build ola.neb -o ola.exe`.

Documentação relacionada: [STDLIB.md](STDLIB.md) (a biblioteca padrão
em classes), [BUILTINS.md](BUILTINS.md) (as funções nativas globais) e
[DESIGN.md](DESIGN.md) (convenções de escrita).

## 1. Primeiro programa

```nebula
falar("Olá, Nebula!")
falar(1 + 2, "somou")
```

Saída: `Olá, Nebula!` e `3 somou`. `falar` imprime os argumentos
separados por espaço. Comentários começam com `#` até o fim da linha —
e com `"""` eles podem ocupar várias linhas:

```nebula
# isto é um comentário
""" e este é um
comentário de bloco """
falar("ok")
```

## 2. Variáveis e tipos

```nebula
declarar nome = "Ada"
declarar idade: inteiro = 36
declarar altura = 1.65
declarar constante PI = 3.141592653589793
declarar nada
falar(nome, idade, altura, PI, nada)
```

- Tipos: `inteiro` (64 bits, estoura com erro — nunca vira negativo
  silenciosamente), `real` (ponto flutuante), `texto`, `booleano`,
  `nulo`, `lista`, `dicionário`.
- `declarar x` sem valor vale `nulo`. Vários de uma vez:
  `declarar a, b = 2, c: texto = "oi"` (sem valor = `nulo`).
- Atribuir sem declarar também cria a variável:
  `resultado = 40 + 2`.
- Anotações `nome: tipo` são verificadas pelo linter (NEB30x);
  `inteiro` também é conferido em tempo de execução em parâmetros.
  Opcional se escreve `tipo?` (= `tipo ou nulo`).

```nebula
declarar apelido: texto? = nulo
se apelido == nulo então
  falar("sem apelido ainda")
fim
```

## 3. Operadores e expressões

```nebula
falar(7 % 3, 2 ^ 10, 7 / 2, 7.0 / 2)
falar("a" + "b", "ab" * 3)
falar(1 < 2 e 3 > 2, nao falso)
falar(2 em [1, 2, 3])
declarar apelido = ""
falar(apelido ou "anônimo")
```

- `inteiro/inteiro` vira real (`7 / 2` = `3.5`); resto é `%`;
  potência é `^`.
- `e`/`ou` retornam operandos (como em Python): `""` é falsy, então
  `apelido ou "anônimo"` vale `"anônimo"`.
- Interpolação em texto com `${expr}`:

```nebula
declarar quem = "mundo"
falar("Olá, ${quem}! 1+1=${1 + 1}")
```

- Atribuição composta e incremento, **como comando**:
  `x += 1`, `x -= 1`, `x *= 2`, `x /= 2`, `x %= 2`, `x++`, `x--`,
  `++x`, `--x` — valem para variável, `obj.campo` e `v[i]`. São açúcar
  de `x = x + 1` etc. (o `neb fmt` imprime a forma longa). Como a
  atribuição na Nebula é statement, `y = x++` não parseia.
- Tupla `(a, b)` é açúcar de lista `[a, b]` (a representação é lista;
  a anotação `tupla[T, U]` também é sobre lista). Desempacotamento:
  `a, b = expr` distribui os elementos de uma lista — a expressão é
  avaliada uma única vez: `prc, i = buscar(id)`. A forma com declaração
  também vale quando só o último nome tem inicializador:
  `declarar prc, i = buscar(id)`.

## 4. Decisões e laços

```nebula
declarar nota = 7
se nota >= 7 então
  falar("aprovado")
senão
  falar("recuperação")
fim

declarar i = 0
enquanto i < 3 faca
  falar(i)
  i = i + 1
fim

para cada fruta em ["maçã", "banana", "uva"] faca
  falar(fruta)
fim

caminhando passo de 0 ate 9 mudando 3 faca
  falar(passo)
fim
```

A variável do `para cada`/`caminhando` é declarada implicitamente.
`parar` sai do laço, `continuar` volta ao início, `quebrar` é sinônimo
de `parar`. Dá para usar `comparar` (`caso`/`outro`) no lugar de cadeias
de `se`.

## 5. Funções

```nebula
função dobro(x)
  retornar x * 2
fim

função soma(a, b = 10) => a + b

função área(r: numero) -> numero
  retornar 3.141592653589793 * r * r
fim

falar(dobro(21), soma(1), soma(1, 2), área(1))
```

- `usando (params)` é opcional; parâmetros podem ter tipo e padrão
  (`b = 10`, `x: inteiro? = nulo`).
- Parâmetro variadic (sempre o último): `...nome: Tipo` coleta os
  argumentos restantes numa lista — `funcao somar_tudo(...nums: inteiro)`
  se chama `somar_tudo(1, 2, 3)` e `nums` é `[1, 2, 3]` (zero argumentos
  → lista vazia). Sem anotação, o elemento é `qualquer`.
- `=>` define função de uma linha ("retornar" implícito).
- Lambdas: `função(x) => x + 1` pode ser passada como valor
  (ex.: `Colecoes.mapear([1, 2], função(x) => x * 2)`).

## 6. Listas e dicionários

```nebula
declarar nums = [3, 1, 2]
nums.colocar(4)
falar(nums.tamanho(), nums[0], nums[-1])
falar(ordenar(nums), inverter(nums))
declarar pessoa = {nome: "Ada", idade: 36}
falar(pessoa["nome"], pessoa.nome, pessoa.idade)
pessoa["cidade"] = "Londres"
falar(chaves(pessoa))
```

- Listas: `colocar/adicionar/empurrar`, `estourar/pop`, `inserir`,
  `remover`, `procurar`, `contem`, `ordenar`, `inverter`, `fatiar`,
  `juntar(separador)`, `mapear`, `filtrar`. Os métodos com ponto que
  transformam a lista (`l.mapear(f)`, `l.filtrar(f)`, `l.ordenar()`,
  `l.inverter()`) **atualizam a própria lista** e a devolvem; as
  funções globais/estáticas equivalentes (`ordenar(l)`,
  `Colecoes.filtrar(l, f)`) devolvem uma lista nova sem mexer na
  original.
- Índices negativos contam do fim; texto indexa por caractere Unicode.
- Dicionários: `d[chave]`, `d.tem(chave)`, `d.apagar(chave)`,
  `chaves(d)`, `valores(d)`. Chaves: nulo, booleano, número ou texto.
- Iterar um dicionário com `para cada` entrega as chaves.

```nebula
para cada chave em {a: 1, b: 2} faca
  falar(chave)
fim
```

## 7. Texto

```nebula
declarar s = "  Olá, Nebula!  "
falar(s.limpar())
falar(s.dividir(","))
falar("a,b,c".dividir(","))
falar(juntar(["x", "y"], "+"))
falar(subtexto("hello", 1, 4), maiusculo("abc"))
falar("abc".começa_com("ab"), tamanho("olá"))
```

A classe `Texto` (em `stdlib/texto.neb`) reúne tudo como métodos
estáticos: `Texto.dividir(s, ",")`, `Texto.preencher(s, 10)`, etc.

## 8. Erros: tentar, capturar, conferir, levantar

```nebula
função mdc_seguro(a, b)
  tentar
    retornar a % b
  capturar erro
    falar("erro:", erro["tipo"], "-", erro["mensagem"])
    retornar nulo
  fim
fim

funcao fatorial(n: inteiro) -> inteiro
  conferir n >= 0 usando "Erro de Valor" detalhes "fatorial espera n >= 0"
  retornar n
fim

falar(mdc_seguro(10, 0))
```

- `capturar erro` liga um dicionário
  `{mensagem, tipo, arquivo, linha, coluna}`.
- `conferir cond detalhes "msg" usando "Tipo"` levanta se falso.
- `levantar "Tipo", "mensagem"` levanta manualmente. Tipos nomeados:
  `Erro de Arquivo`, `Erro de Valor`, `Erro de Tipo`, `Erro de Índice`,
  `Erro de Conversão`, `Erro de Tempo`, `Erro de Processo`.

## 9. Classes, herança e métodos estáticos

```nebula
classe Animal
  declarar nome = ""
  declarar energia = 10

  funcao falar_valor usando (esse)
    retornar esse.nome + " tem " + texto(esse.energia) + " de energia"
  fim
fim

classe Cachorro extende Animal
  funcao latir usando (esse)
    retornar "au au, eu sou " + esse.nome
  fim
fim

declarar rex = Cachorro()
rex.nome = "Rex"
falar(rex.latir())
falar(rex.falar_valor())
```

- O construtor é `construtor` (ou `principal`). Campos `declarar`
  viram atributos com valor padrão; `esse.campo = x` cria/define campo.
- **`esse` é implícito**: métodos podem omiti-lo da lista de
  parâmetros — o runtime injeta. Declarar `esse` explicitamente
  (`funcao m usando (esse, ...)`) também funciona.
- **Método sem `esse` é estático**: chamado na classe, não na
  instância. A palavra-chave `estático` deixa a intenção explícita
  (e é erro se o método declarar `esse`):

```nebula
classe Util
  estatico funcao dobro usando (n)
    retornar n * 2
  fim
fim
falar(Util.dobro(21))
```

Método de instância chamado pela classe é erro em tempo de execução.
`super.metodo()` chama o método da superclasse.

## 10. Enums

```nebula
enum Cor
  VERMELHO
  VERDE
  AZUL
fim

declarar c = Cor.AZUL
falar(c.nome, c == Cor.AZUL)
```

## 11. Módulos e a biblioteca padrão

```nebula
de texto importar Texto
de matematica importar Matematica, PI
importar colecoes como col

falar(Texto.maiusculo("nebula"))
falar(Matematica.fatorial(5), PI)
```

- A forma canônica é **módulo primeiro**: `de <modulo> importar <nomes>`
  — você escolhe de onde vem e só então o quê (no LSP, o completion
  sugere os módulos após `de` e os exports daquele módulo após
  `importar`). A forma antiga `importar <nomes> de <modulo>` continua
  valendo; `neb fmt` a reescreve para a canônica.
- `importar modulo como m` traz o namespace (`m.nome`);
  `importar modulo` traz os públicos.
- Nomes começando com `_` são privados.
- Importar **não executa** código solto do módulo (só definições e
  `declarar` puros) — por isso módulos inicializam tabelas, não I/O.
- A biblioteca padrão é orientada a classes utilitárias sobre um
  núcleo nativo: `Texto`, `Matematica`, `Colecoes` (Conjunto, Pilha,
  Fila, Deque, MapaOrdenado, Contador, Matriz), `MatrizDensa`,
  `Arquivos`/`Caminho`/`Diretorio`, `Tempo`/`Instante`/`DataHora`,
  `Gerador`/`Uuid`, `Json`, `Toml`, `Csv`, `Regex`, `Serializacao`,
  `Janela`/`Jogo`... A referência completa da API está em
  [STDLIB.md](STDLIB.md) (módulo a módulo, gerada das doc-comments do
  código); os builtins globais (núcleo, para infraestrutura) em
  `BUILTINS.md`.

## 12. Doc-comments (documentação no LSP)

Um bloco de comentários `#` imediatamente acima de uma definição vira
a documentação daquela função/classe no hover e no completion:

```nebula
# Calcula a área do círculo para um raio dado.
# Retorna um real.
função area(r: numero) -> numero => 3.141592653589793 * r * r

# Uma conta bancária simples.
classe Conta
  declarar saldo = 0
  # Deposita e devolve o novo saldo.
  funcao depositar usando (esse, valor)
    esse.saldo = esse.saldo + valor
    retornar esse.saldo
  fim
fim
```

## 13. Janela e jogos (visão rápida)

```nebula
de janela importar Janela
de jogo importar LacoDeJogo

declarar janela = Janela(800, 600, "Minha janela")
declarar x = 100

funcao atualizar(dt)
  se janela.tecla_esta_pressionada("direita") então
    x = x + 1
  fim
  se janela.tecla_pressionada("escape") então
    janela.fechar()
  fim
fim

funcao desenhar(sup)
  sup.janela().limpar(0)
  sup.desenhar_circulo(x, 300, 20, 16711680)
  sup.desenhar_texto(20, 20, "setas movem - ESC sai", 16777215)
fim

LacoDeJogo.executar(janela, atualizar, desenhar, 60)
```

- `tecla_pressionada(nome)` é borda (só no quadro do aperto);
  `tecla_esta_pressionada(nome)` é nível (enquanto segurada).
  Os dois **só contam com a janela focada**.
- `esperar_evento(ms)` devolve um `Evento` ou `nulo` ao expirar —
  loops baseados em evento nunca bloqueiam além do timeout.
- Maximizar/redimensionar arrastando: a janela estica o desenho
  mantendo a proporção (letterbox) e o mouse continua batendo com
  as coordenadas lógicas.

Veja `jogo.neb` para `Sprite`, `Grupo`, colisões e o loop de passo
fixo, e os demos em `exemplos/` e `projetos/`.
