# Biblioteca padrão da Nebula (`stdlib/`)

A API pública da linguagem mora aqui: **classes utilitárias**
(`Texto`, `Matematica`, `Arquivos`, `Janela`...) sobre um núcleo
mínimo de funções nativas. Para código novo, prefira estas
classes; os builtins globais estão em [BUILTINS.md](BUILTINS.md)
e são o núcleo/compatibilidade (ver [DESIGN.md](DESIGN.md) §1).

Este arquivo é **gerado** das doc-comments de `stdlib/*.neb`
(a mesma fonte do hover do LSP) — para regenerar após editar
a stdlib: `python scripts/gen_stdlib_docs.py` (a partir de
`rustneb/`). Convenções de escrita: [DESIGN.md](DESIGN.md);
tutorial: [TUTORIAL.md](TUTORIAL.md).

## Tier 1 — texto, matemática, coleções e valores

### `texto` (`stdlib/texto.neb`)

neblib 0.1.0 — texto: operações sobre strings (Tier 1, desde 0.1.0) Classe utilitária: métodos sem `esse` são estáticos, chamados na classe (ex.: Texto.dividir(s, ",")). O núcleo é nativo (nebrt); este módulo é a camada pública em Nebula (docs/DESIGN.md §1).

#### classe `Texto`

Operações sobre textos (statico). Use Texto.maiusculo(s) ou o método da string s.maiusculo.

- `estático dividir(s: texto, sep: texto) -> lista` — Separa `s` por `sep` (sep vazio quebra em caracteres). Erro se tipos errados.
- `estático juntar(partes: lista, sep: texto = "") -> texto` — Junta os itens (convertidos para texto) com `sep` entre eles. Junta itens convertidos para texto separando por `sep`.
- `estático limpar(s: texto) -> texto` — Remove espaços das pontas. Remove espaços das pontas do texto.
- `estático substituir(s: texto, antes: texto, por: texto) -> texto` — Substitui todas as ocorrências de `antes` por `por`.
- `estático comeca_com(s: texto, prefixo: texto) -> booleano` — Verdadeiro se o texto começa com o prefixo.
- `estático termina_com(s: texto, sufixo: texto) -> booleano` — Verdadeiro se o texto termina com o sufixo.
- `estático encontrar(s: texto, sub: texto) -> inteiro` — Índice (em caracteres) da 1ª ocorrência de `sub`, ou -1 se não achar. Índice (em caracteres) da primeira ocorrência, ou -1 se não achar.
- `estático subtexto(s: texto, ini: inteiro, final: inteiro ou nulo = nulo) -> texto` — Trecho [ini, final) em caracteres (índices negativos contam do fim). Trecho [ini, final) em caracteres; índices negativos contam do fim.
- `estático maiusculo(s: texto) -> texto` — Texto em maiúsculas.
- `estático minusculo(s: texto) -> texto` — Texto em minúsculas.
- `estático codigo_char(s: texto) -> inteiro` — Código (inteiro) do primeiro caractere de `s`. Código Unicode do primeiro caractere do texto.
- `estático caractere(cod: inteiro) -> texto` — Caractere de 1 letra a partir do código inteiro. Caractere de 1 letra a partir do código inteiro (ex.: caractere(65) = "A").
- `estático repetir(s: texto, n: inteiro) -> texto` — `s` repetido `n` vezes (n <= 0 produz ""). O texto repetido n vezes (n <= 0 produz "").
- `estático preencher(s: texto, largura: inteiro, caractere: texto = " ") -> texto` — `s` completado à direita com `caractere` até `largura` caracteres. Completa à direita com `caractere` até atingir `largura` caracteres.
- `estático preencher_esquerda(s: texto, largura: inteiro, caractere: texto = " ") -> texto` — `s` completado à esquerda com `caractere` até `largura` caracteres. Completa à esquerda com `caractere` até atingir `largura`.
- `estático contar(s: texto, sub: texto) -> inteiro` — Quantas vezes `sub` ocorre em `s` (sub vazio conta 0). Quantas vezes `sub` ocorre no texto (sub vazio conta 0).

#### classe `ConstrutorDeTexto`

Construtor de texto (builder): acumula pedaços e junta no fim. Builder de texto: acumule pedaços com adicionar/adicionar_linha e feche com construir().

- `construtor()`
- `adicionar(s: texto) -> ConstrutorDeTexto` — Acumula texto(s) no builder. Devolve o próprio builder.
- `adicionar_linha(s: texto) -> ConstrutorDeTexto` — Como adicionar, mas acrescenta quebra de linha no fim.
- `construir() -> texto` — Junta tudo que foi acumulado, em ordem.
- `limpar() -> ConstrutorDeTexto` — Esvazia o builder.
- `tamanho() -> inteiro` — Caracteres do texto já construído.

### `matematica` (`stdlib/matematica.neb`)

neblib 0.1.0 — matematica: funções numéricas (Tier 1, desde 0.1.0) Classe utilitária (métodos estáticos, sem `esse`): Matematica.fatorial(5). Núcleo trig/log/exp é nativo (nebrt); o resto é Nebula puro.

Constantes do módulo: `PI`, `E`.

#### classe `Matematica`

Funções numéricas (statico). Constantes de módulo: PI e E.

- `estático piso(x: numero) -> inteiro` — Delegam aos nativos numéricos existentes. Maior inteiro menor ou igual a x.
- `estático teto(x: numero) -> inteiro` — Menor inteiro maior ou igual a x.
- `estático arredondar(x: numero) -> inteiro` — Arredonda para o inteiro mais próximo.
- `estático absoluto(x: numero) -> numero` — Valor absoluto (funciona com inteiro e real).
- `estático raiz_quadrada(x: numero) -> real` — Raiz quadrada (real). Para inteiro exato prefira verificar o retorno.
- `estático seno(x: numero) -> real` — Seno em radianos.
- `estático cosseno(x: numero) -> real` — Cosseno em radianos.
- `estático tangente(x: numero) -> real` — Tangente em radianos.
- `estático arco_seno(x: numero) -> real` — Arco seno em radianos; x deve estar em [-1, 1], senão Erro de Valor.
- `estático arco_cosseno(x: numero) -> real` — Arco cosseno em radianos; x deve estar em [-1, 1], senão Erro de Valor.
- `estático arco_tangente(x: numero) -> real` — Arco tangente em radianos.
- `estático logaritmo(x: numero) -> real` — Logaritmo natural; x deve ser positivo, senão Erro de Valor.
- `estático log10(x: numero) -> real` — Logaritmo base 10; x deve ser positivo, senão Erro de Valor.
- `estático exponencial(x: numero) -> real` — e^x.
- `estático potencia(base: numero, expoente: numero) -> numero` — base ^ expoente. base elevada a expoente (operador ^).
- `estático quadrado(x: numero) -> numero` — x ao quadrado.
- `estático cubo(x: numero) -> numero` — x ao cubo.
- `estático fatorial(n: inteiro) -> inteiro` — n! para inteiro n >= 0 (estouro de i64 vira erro de runtime). n! para inteiro n >= 0. Estouro de inteiro vira erro de runtime.
- `estático mdc(a: inteiro, b: inteiro) -> inteiro` — Maior divisor comum (sempre >= 0); mdc(0, 0) = 0. Maior divisor comum de a e b (sempre >= 0); mdc(0, 0) = 0.
- `estático mmc(a: inteiro, b: inteiro) -> inteiro` — Menor múltiplo comum (>= 0); mmc com zero = 0.
- `estático fibonacci(n: inteiro) -> inteiro` — n-ésimo termo de Fibonacci (fibonacci(0) = 0, fibonacci(1) = 1). n-ésimo termo de Fibonacci (fibonacci(0)=0, (1)=1).
- `estático area_circulo(r: numero) -> real` — π·r². Área do círculo de raio r: PI * r * r.
- `estático somar_seguro(a: numero, b: numero) -> numero?` — Aritmética com estouro capturado: retornam nulo quando a operação levantaria erro (estouro de inteiro, divisão por zero, tipos errados). a + b, ou nulo se estourar/der erro.
- `estático subtrair_seguro(a: numero, b: numero) -> numero?` — a - b, ou nulo se estourar/der erro.
- `estático multiplicar_seguro(a: numero, b: numero) -> numero?` — a * b, ou nulo se estourar/der erro.
- `estático dividir_seguro(a: numero, b: numero) -> numero?` — a / b, ou nulo em divisão por zero/tipos errados.

#### classe `Fracao`

Fração reduzida (denominador sempre positivo). Fração reduzida numerador/denominador (denominador sempre positivo).

- `construtor(numerador: inteiro, denominador: inteiro = 1)`
- `numerador() -> inteiro`
- `denominador() -> inteiro`
- `somar(outra: Fracao) -> Fracao` — Soma de frações (nova Fracao reduzida).
- `subtrair(outra: Fracao) -> Fracao` — Diferença de frações.
- `multiplicar(outra: Fracao) -> Fracao` — Produto de frações.
- `dividir(outra: Fracao) -> Fracao` — Quociente de frações (outra não pode ser zero).
- `igual_a(outra: Fracao) -> booleano` — Igualdade de valor, mesmo com formas diferentes.
- `comparar_com(outra: Fracao) -> inteiro` — -1 se menor, 0 se igual, 1 se maior.
- `para_real() -> real` — Valor decimal da fração (numerador/denominador).
- `texto() -> texto`

#### classe `Complexo`

Número complexo (parte real + imaginária). Número complexo (real + imagi). Operações devolvem novos Complexo.

- `construtor(real = 0, imag = 0)`
- `somar(alvo: Complexo) -> Complexo`
- `subtrair(alvo: Complexo) -> Complexo`
- `multiplicar(alvo: Complexo) -> Complexo`
- `dividir(alvo: Complexo) -> Complexo`
- `conjugado() -> Complexo` — O conjugado (imag com sinal trocado).
- `modulo() -> real` — Módulo (distância da origem): sqrt(re² + im²).
- `igual_a(alvo: Complexo) -> booleano`
- `texto()`

#### classe `GrandeInteiro`

Inteiro arbitrário (sinal + dígitos em base 1000, little-endian). Soma, subtração, multiplicação e comparação; divisão fica para depois. Inteiro arbitrário (base 1000). Soma, subtração, multiplicação e comparação; sem divisão na v1.

- `construtor(valor = 0)`
- `estático de_inteiro(n: inteiro) -> GrandeInteiro` — Cria a partir de um inteiro i64.
- `estático de_texto(s: texto) -> GrandeInteiro` — Cria a partir de texto decimal, com sinal opcional.
- `comparar_com(alvo: GrandeInteiro ou inteiro) -> inteiro` — -1/0/1 comparando com outro inteiro grande ou i64. Aceita inteiro também.
- `igual_a(alvo: GrandeInteiro ou inteiro) -> booleano`
- `somar(alvo: GrandeInteiro ou inteiro) -> GrandeInteiro`
- `subtrair(alvo: GrandeInteiro ou inteiro) -> GrandeInteiro`
- `multiplicar(alvo: GrandeInteiro ou inteiro) -> GrandeInteiro`
- `para_inteiro() -> inteiro` — Converte para inteiro i64; erro (Erro de Valor) se não couber. Converte para i64; Erro de Valor se não couber.
- `texto()`

### `colecoes` (`stdlib/colecoes.neb`)

neblib 0.1.0 — colecoes: estruturas sobre lista/dicionario (Tier 1, desde 0.1.0) Colecoes sao classes Nebula sobre os valores da linguagem (sem nativo novo). Elementos nao-hashable em Conjunto/MapaOrdenado/Contador dao o erro padrao de chave de dicionario.

#### classe `Conjunto`

Conjunto sem repetidos, sobre dicionario (preserva ordem de insercao). Conjunto sem repetidos sobre dicionário (ordem de inserção). Elementos precisam ser chaves válidas.

- `construtor(...inicial: qualquer)`
- `adicionar(v: qualquer) -> Conjunto` — Adiciona v (sem duplicar). Devolve o conjunto.
- `remover(v: qualquer) -> booleano` — Remove v; verdadeiro se existia.
- `contem(v: qualquer) -> booleano` — Verdadeiro se v está no conjunto.
- `tamanho() -> inteiro`
- `vazio() -> booleano`
- `para_lista() -> lista` — Elementos em ordem de inserção.
- `limpar() -> Conjunto`
- `unir(alvo: Conjunto) -> Conjunto` — Novo conjunto com os elementos dos dois.
- `intersecao(alvo: Conjunto) -> Conjunto` — Novo conjunto só com elementos comuns.
- `diferenca(alvo: Conjunto) -> Conjunto` — Novo conjunto: elementos deste que não estão no outro.
- `igual_a(alvo: Conjunto) -> booleano` — Mesmos elementos (ordem não importa).
- `texto() -> texto`

#### classe `Pilha`

Pilha (ultimo entra, primeiro sai). Pilha LIFO: empurrar no topo, retirar do topo.

- `construtor(...inicial: qualquer)`
- `empurrar(v: qualquer) -> Pilha` — Coloca v no topo.
- `retirar() -> qualquer` — Remove e devolve o topo. Erro de Valor se vazia.
- `topo() -> qualquer` — Espiando o topo sem remover. Erro de Valor se vazia.
- `tamanho() -> inteiro`
- `vazia() -> booleano`
- `para_lista() -> lista`
- `limpar() -> Pilha`

#### classe `Fila`

Fila FIFO com ponteiro de início (sem custo quadrático). Fila (primeiro entra, primeiro sai), com ponteiro de inicio.

- `construtor(...inicial: qualquer)`
- `entrar(v: qualquer) -> Fila` — Enfileira v no fim.
- `sair() -> qualquer` — Remove e devolve o primeiro da fila. Erro de Valor se vazia. Remove e devolve o maior. Erro de Valor se vazia.
- `frente() -> qualquer` — Primeiro da fila, sem remover. Erro de Valor se vazia. O maior, sem remover. Erro de Valor se vazia.
- `tamanho() -> inteiro`
- `vazia() -> booleano`
- `para_lista() -> lista`

#### classe `Deque`

Deque (fila de duas pontas). Deque: adicionar/remover nas duas pontas.

- `construtor(...inicial: qualquer)`
- `adicionar_direita(v: qualquer) -> Deque` — Acrescenta à direita.
- `adicionar_esquerda(v: qualquer) -> Deque` — Acrescenta à esquerda.
- `remover_direita() -> qualquer` — Remove e devolve o da direita. Erro de Valor se vazio.
- `remover_esquerda() -> qualquer` — Remove e devolve o da esquerda. Erro de Valor se vazio.
- `direita() -> qualquer`
- `esquerda() -> qualquer`
- `tamanho() -> inteiro`
- `vazio() -> booleano`
- `para_lista() -> lista`
- `limpar() -> Deque`

#### classe `FilaDePrioridade`

Fila de prioridade (heap binario maximo): sai sempre o maior elemento. Elementos precisam ser comparaveis com > (numeros, textos...). Heap binário máximo: sair() devolve sempre o maior elemento. Elementos precisam ser comparáveis com >.

- `construtor(...inicial: qualquer)`
- `entrar(v: qualquer) -> FilaDePrioridade` — Insere v mantendo a propriedade do heap.
- `sair() -> qualquer`
- `frente() -> qualquer`
- `tamanho() -> inteiro`
- `vazia() -> booleano`

#### classe `MapaOrdenado`

Mapa que lembra a ordem de definicao das chaves. Mapa que lembra a ordem de primeira definição de cada chave.

- `construtor()`
- `definir(chave: qualquer, valor: qualquer) -> MapaOrdenado` — Define chave=valor (mantém a posição se a chave já existe).
- `obter_ou(chave: qualquer, padrao: qualquer = nulo) -> qualquer` — Valor da chave ou padrao se não existir.
- `obter(chave: qualquer) -> qualquer` — Igual a obter_ou sem padrão (ausente = nulo).
- `tem(chave: qualquer) -> booleano` — Verdadeiro se a chave existe.
- `remover(chave: qualquer) -> booleano` — Remove a chave; verdadeiro se existia.
- `chaves() -> lista` — Chaves em ordem de definição.
- `valores() -> lista` — Valores na ordem das chaves.
- `itens() -> lista` — Pares [chave, valor] na ordem das chaves.
- `tamanho() -> inteiro`
- `vazio() -> booleano`
- `limpar() -> MapaOrdenado`
- `texto() -> texto`

#### classe `Contador`

Contagem de ocorrencias por item. Conta ocorrências por item (como collections.Counter).

- `construtor(...inicial: qualquer)`
- `adicionar(item: qualquer, n: inteiro = 1) -> Contador` — Soma n à contagem do item (some a chave se zerar).
- `contar(item: qualquer) -> inteiro` — Contagem atual do item (0 se ausente).
- `remover(item: qualquer, n: inteiro = 1) -> Contador`
- `itens_por_contagem() -> lista` — Pares [item, contagem] do maior para o menor.
- `mais_comum() -> lista?` — Par [item, contagem] mais frequente, ou nulo se vazio.
- `tamanho() -> inteiro`
- `total() -> inteiro`
- `texto() -> texto`

#### classe `Matriz`

Matriz densa (lista de linhas retangulares). Matriz densa simples (lista de listas) — para álgebra densa use MatrizDensa de matrizd.neb.

- `construtor(...linhas: lista)`
- `estático zeros(nlinhas: inteiro, ncolunas: inteiro) -> Matriz`
- `estático identidade(n: inteiro) -> Matriz`
- `obter(i: inteiro, j: inteiro) -> qualquer` — Elemento (i, j); Erro de Índice fora da matriz.
- `definir(i: inteiro, j: inteiro, v: qualquer) -> Matriz` — Define o elemento (i, j). Devolve a matriz.
- `dimensoes() -> lista`
- `nlinhas() -> inteiro`
- `ncolunas() -> inteiro`
- `somar(outra: Matriz) -> Matriz` — Soma elemento a elemento (formas iguais).
- `multiplicar(outra: Matriz) -> Matriz` — Produto de matrizes clássico.
- `transpor() -> Matriz` — Troca linhas por colunas.
- `igual_a(outra: Matriz) -> booleano`
- `texto() -> texto`

#### classe `Colecoes`

Utilitários estáticos sobre listas (devolvem listas novas).

- `estático mapear(lista: lista, f: função) -> lista` — Aplica f a cada elemento.
- `estático filtrar(lista: lista, f: função) -> lista` — Só os elementos em que f(x) é verdadeiro.
- `estático reduzir(lista: lista, f: função, inicial: qualquer) -> qualquer` — Acumula f(acumulado, item) começando de inicial.
- `estático zip(a: lista, b: lista) -> lista` — Pares [a[i], b[i]] até esgotar a menor lista.
- `estático unico(lista: lista) -> lista` — Primeira ocorrência de cada elemento, na ordem.
- `estático todos(lista: lista, f: função) -> booleano` — Verdadeiro se f vale para todos (lista vazia = verdadeiro).
- `estático algum(lista: lista, f: função) -> booleano` — Verdadeiro se f vale para algum (lista vazia = falso).
- `estático ordenar_com(lista: lista, cmp: função) -> lista` — Copia ordenada pelo comparador cmp(a, b) (negativo se a vem antes). Cópia ordenada por cmp(a, b) < 0. Não altera a original.

### `valores` (`stdlib/valores.neb`)

neblib 0.1.0 — valores: opcionais e valores restritos (Tier 1, desde 0.1.0) Adaptado do esboço docs/valores.neb: classes Nebula, nomes ASCII. Observação: "alvo" é palavra reservada, por isso os parâmetros se chamam "alvo".

#### classe `ValorOpcional`

Valor de um tipo ou nulo, com operacoes que propagam a ausencia. Valor de um tipo ou nulo. Operações com nulo: nulo+x = x, x*nulo = x, qualquer/0 com ausência = 0 (ver __operar).

- `construtor(tipo_nome: texto, x: qualquer = nulo)`
- `existe() -> booleano` — Verdadeiro se há valor presente.
- `valor() -> qualquer` — O valor interno (ou nulo).
- `valor_ou(padrao: qualquer) -> qualquer` — O valor se existir, senão o padrão.
- `definir(x: qualquer) -> ValorOpcional` — Define um novo valor (checa tipo se já houver um). Devolve o próprio opcional.
- `limpar_valor() -> ValorOpcional` — Volta a ficar ausente (nulo).
- `somar(alvo: qualquer) -> qualquer`
- `multiplicar(alvo: qualquer) -> qualquer`
- `dividir(alvo: qualquer) -> qualquer`

#### classe `NumeroOpcional` extende `ValorOpcional`

Opcional numérico: existe() é verdadeiro para inteiro e real.

- `construtor(x: numero = nulo)`
- `existe() -> booleano`
- `texto()`

#### classe `TextoOpcional` extende `ValorOpcional`

Opcional de texto com tamanho/maiusculo/minusculo seguros para ausência.

- `construtor(x: texto = nulo)`
- `tamanho() -> inteiro`
- `maiusculo() -> texto`
- `minusculo() -> texto`
- `multiplicar(alvo)`
- `dividir(alvo)`
- `texto()`

#### classe `BooleanoOpcional` extende `ValorOpcional`

Opcional booleano com negar() e verdadeiro_ou().

- `construtor(x: booleano = nulo)`
- `negar() -> BooleanoOpcional`
- `verdadeiro_ou(padrao: booleano) -> booleano`
- `somar(alvo)`
- `multiplicar(alvo)`
- `dividir(alvo)`
- `texto()`

#### classe `ListaOpcional` extende `ValorOpcional`

Opcional de lista; adicionar_item cria a lista se ausente.

- `construtor(x: lista = nulo)`
- `tamanho() -> inteiro`
- `adicionar_item(item: qualquer) -> ListaOpcional`
- `multiplicar(alvo)`
- `dividir(alvo)`
- `texto()`

#### classe `StringLiteral`

Texto restrito a um conjunto de opcoes (como um enum dinamico). Texto restrito a um conjunto de opções (enum dinâmico validado).

- `construtor(opcoes: lista)`
- `definir(string_lit: texto) -> StringLiteral` — Fixa o literal se estiver nas opções, senão Erro de Valor.
- `valor() -> texto`
- `texto()`

#### classe `IntervaloNumerico`

Numero restrito a um intervalo [minimo, maximo]. Número restrito a [minimo, maximo], com definir (checa) e ajustar (clampa).

- `construtor(minimo: numero, maximo: numero)`
- `definir(x: numero) -> IntervaloNumerico`
- `ajustar(x: numero) -> IntervaloNumerico` — Clampa x ao intervalo e fixa.
- `valor() -> numero`
- `texto()`

- `eh_opcional(x: qualquer) -> booleano` — Verdadeiro se x é instância de alguma classe *Opcional.

### `erros` (`stdlib/erros.neb`)

neblib 0.1.0 — erros: tipos nomeados e leitura do dict de erro (Tier 1, desde 0.1.0) Os tipos nomeados nascem dos nativos (NativeError::Typed em nebrt); este modulo le o dict entregue ao `capturar` e expoe os nomes.

#### classe `Erros`

Leitura do dict de erro do `capturar` e nomes dos tipos nomeados.

- `estático nomes() -> lista` — Todos os tipos de erro nomeados conhecidos.
- `estático tipo_de(erro: dicionário) -> texto` — Campo tipo do dict de erro.
- `estático mensagem_de(erro: dicionário) -> texto` — Campo mensagem do dict de erro.
- `estático eh_tipo(erro: dicionário, nome: texto) -> booleano` — O tipo do erro é o nome dado?
- `estático tentar_ou(f: função, padrao: qualquer) -> qualquer` — Chama f(); se levantar qualquer erro, devolve `padrao`. Chama f(); se levantar qualquer erro, devolve padrao.

### `bytes` (`stdlib/bytes.neb`)

neblib 0.1.0 — bytes: buffer de bytes e leitura/escrita endian (Tier 1, desde 0.1.0) Implementacao Nebula sobre lista de inteiros 0..255 (mesma API do buffer nativo opaco, que substitui esta lista no futuro sem mudar o contrato).

#### classe `Bytes`

Buffer mutavel de bytes. Buffer mutável de bytes (0..255). Construtor aceita lista, texto ou outro Bytes.

- `construtor(inicial: qualquer = nulo)`
- `estático de_lista(lista: lista) -> Bytes` — Cria validando cada inteiro em 0..255.
- `estático de_texto(s: texto) -> Bytes` — Bytes dos códigos dos caracteres de s (cada um <= 255).
- `estático de_hex(s: texto) -> Bytes` — Decodifica hexadecimal (comprimento par, dígitos 0-9a-f).
- `adicionar(b: inteiro) -> Bytes` — Acrescenta um byte (0..255), senão Erro de Valor.
- `adicionar_todos(lista: lista) -> Bytes` — Acrescenta todos os bytes da lista, validando.
- `adicionar_texto(s: texto) -> Bytes` — Acrescenta os códigos dos caracteres de s (<= 255).
- `obter(i: inteiro) -> inteiro` — Byte no índice i (negativo conta do fim). Erro de Índice fora.
- `definir(i: inteiro, b: inteiro) -> Bytes` — troca o byte do índice i.
- `tamanho() -> inteiro`
- `vazio() -> booleano`
- `para_lista() -> lista` — Cópia como lista de inteiros 0..255.
- `para_texto() -> texto` — Converte cada byte em caractere pelo código.
- `para_hex() -> texto` — Hexadecimal minúsculo, dois dígitos por byte.
- `para_base64() -> texto` — Base64 padrão com preenchimento =.
- `estático de_base64(s: texto) -> Bytes` — Decodifica base64 padrão.
- `igual_a(alvo: Bytes) -> booleano` — Mesmos bytes, em ordem.
- `limpar() -> Bytes`

#### classe `LeitorDeBytes`

Leitor sequencial sobre Bytes (com inteiros em grande/pequena endian). Leitor sequencial sobre Bytes, com inteiros em grande/pequena endian (16/32 bits, com sinal).

- `construtor(bytes: Bytes ou lista)`
- `restantes() -> inteiro`
- `no_fim() -> booleano`
- `ler_byte() -> inteiro` — Lê um byte. Erro de Valor no fim.
- `ler_bytes(n: inteiro) -> Bytes` — Lê n bytes. Erro de Valor se faltarem.
- `ler_inteiro16(final: texto = "grande") -> inteiro` — Lê 16 bits com sinal; final é "grande" (padrão) ou "pequeno".
- `ler_inteiro32(final: texto = "grande") -> inteiro` — Lê 32 bits com sinal; final "grande" ou "pequeno".
- `ler_texto(n: inteiro) -> texto` — Lê n bytes e converte para texto pelos códigos.

#### classe `EscritorDeBytes`

Escritor sequencial: acumula em um Bytes. Escritor sequencial: acumula num Bytes com inteiros endian.

- `construtor()`
- `adicionar_byte(b: inteiro) -> EscritorDeBytes`
- `adicionar_bytes(bs: Bytes ou lista) -> EscritorDeBytes`
- `adicionar_inteiro16(v: inteiro, final: texto = "grande") -> EscritorDeBytes` — Escreve v em 16 bits (aceita -32768..65535).
- `adicionar_inteiro32(v: inteiro, final: texto = "grande") -> EscritorDeBytes` — Escreve v em 32 bits (aceita -2^31..2^32-1).
- `adicionar_texto(s: texto) -> EscritorDeBytes`
- `tamanho() -> inteiro`
- `para_bytes() -> Bytes`

## Tier 2 — entrada/saída, sistema e tempo

### `es` (`stdlib/es.neb`)

neblib 0.1.0 — es: entrada e saida (Tier 2, desde 0.1.0)

#### classe `Es`

Entrada/saída simples: escrever (sem quebra), escrever_linha, perguntar com prompt.

- `estático escrever(s: texto) -> nulo`
- `estático escrever_linha(s: texto) -> nulo`
- `estático escrever_erro(s: texto) -> nulo`
- `estático entrada() -> texto?` — Lê uma linha do stdin; nulo no fim da entrada (EOF).
- `estático perguntar(prompt: texto = "") -> texto?` — Mostra o prompt sem quebra e lê uma linha; nulo no EOF.

#### classe `LeitorDeLinhas`

Leitor de linhas sobre lista/texto/arquivo (EOF devolve nulo). Itera linhas de um texto ou arquivo; ler_linha devolve nulo no fim.

- `construtor(linhas: lista)`
- `estático de_texto(s: texto) -> LeitorDeLinhas` — Divide o texto por \n (descarta a última quebra final).
- `estático de_arquivo(caminho: texto) -> LeitorDeLinhas` — Lê o arquivo inteiro e o divide em linhas. Erro de Arquivo se falhar.
- `ler_linha() -> texto?` — Próxima linha, ou nulo no fim.
- `restantes() -> inteiro`
- `no_fim() -> booleano`
- `ler_todas() -> lista` — Todas as linhas restantes (a partir da posição atual).
- `reiniciar() -> LeitorDeLinhas`

### `arquivo` (`stdlib/arquivo.neb`)

neblib 0.1.0 — arquivo: acesso a caminhos do sistema (Tier 2, desde 0.1.0) Arquivo guarda so o caminho (sem handle aberto); o I/O usa os nativos.

#### classe `InfoArquivo`

Metadados de um caminho: existe, eh_arquivo, eh_diretorio, tamanho (bytes) e modificado (época Unix).

- `construtor(caminho: texto ou Caminho)`
- `texto() -> texto`

#### classe `Arquivo`

Arquivo pelo caminho (sem handle aberto): ler/escrever/anexar e metadados.

- `construtor(caminho: texto ou Caminho)`
- `texto() -> texto` — O caminho como texto.
- `estático info_de(caminho: texto ou Caminho) -> InfoArquivo`
- `ler() -> texto` — Lê o conteúdo como texto. Erro de Arquivo se falhar.
- `ler_bytes() -> lista` — Lê como lista de bytes 0..255.
- `escrever(conteudo: texto) -> Arquivo` — Sobrescreve o arquivo com o conteúdo. Devolve o Arquivo.
- `anexar(conteudo: texto) -> Arquivo` — Acrescenta ao final (cria se não existir).
- `existe() -> booleano` — Verdadeiro se o caminho existe.
- `tamanho() -> inteiro` — Tamanho em bytes. Erro de Arquivo se não existir.
- `info() -> InfoArquivo` — Metadados atuais do caminho.
- `apagar() -> Arquivo` — Remove o arquivo/diretório vazio.
- `renomear(novo_caminho: texto ou Caminho) -> Arquivo` — Renomeia e atualiza o caminho do objeto.

### `caminho` (`stdlib/caminho.neb`)

neblib 0.1.0 — caminho: manipulacao de caminhos como texto (Tier 2, desde 0.1.0) Separadores '/' e '\' sao aceitos; a saida usa '/'.

#### classe `Caminho`

Caminho como texto: nome, extensão, diretório, absoluto. Aceita / e \ como separadores.

- `construtor(texto_caminho: qualquer)` — Aceita texto, outro Caminho ou qualquer objeto com método texto() (Arquivo, Diretorio): o valor guardado é texto(...) do argumento.
- `estático juntar(a: texto ou Caminho, b: texto ou Caminho) -> Caminho` — Junta dois caminhos com um separador (ignora bordas repetidas).
- `texto() -> texto`
- `eh_absoluto() -> booleano` — Começa com / ou com letra seguida de : (Windows).
- `absoluto() -> texto` — Se relativo, resolve contra o diretório atual.
- `com(alvo: texto ou Caminho) -> Caminho` — Novo Caminho: este juntado com alvo.
- `diretorio() -> texto` — Parte do diretório ("" se não houver separador).
- `nome() -> texto` — Último componente do caminho.
- `extensao() -> texto` — Extensão sem o ponto ("" se não houver).
- `nome_sem_extensao() -> texto` — Nome sem a extensão.

### `diretorio` (`stdlib/diretorio.neb`)

neblib 0.1.0 — diretorio: listagem e criacao (Tier 2, desde 0.1.0)

#### classe `Diretorio`

Listagem (simples/recursiva), criação e remoção de diretórios.

- `construtor(caminho: texto ou Caminho)`
- `texto() -> texto` — O caminho como texto.
- `estático criar(caminho: texto ou Caminho) -> Diretorio` — Cria o diretório e ancestrais. Devolve Diretorio(caminho).
- `estático remover(caminho: texto ou Caminho) -> nulo` — Remove a árvore inteira do caminho (cuidado!).
- `estático existe(caminho: texto ou Caminho) -> booleano`
- `listar() -> lista` — Nomes das entradas diretas, ordenados.
- `listar_recursivo() -> lista` — Caminhos completos de tudo abaixo, em profundidade.
- `infos() -> lista` — InfoArquivo de cada entrada direta.

### `sistema` (`stdlib/sistema.neb`)

neblib 0.1.0 — sistema: ambiente e plataforma (Tier 2, desde 0.1.0)

#### classe `Sistema`

Ambiente e plataforma: argumentos, variáveis, SO/arquitetura, sair.

- `estático argumentos() -> lista` — Argumentos do programa (sem o executável).
- `estático variavel(nome: texto, padrao: qualquer = nulo) -> qualquer` — Valor da variável de ambiente ou padrao se ausente.
- `estático definir_variavel(nome: texto, valor: qualquer) -> nulo` — Define a variável no processo (valor nulo remove).
- `estático operacional() -> texto` — Nome do sistema operacional.
- `estático arquitetura() -> texto`
- `estático diretorio_atual() -> texto` — Diretório de trabalho atual (absoluto).
- `estático sair(codigo: inteiro = 0) -> nulo` — Encerra o processo com o código dado.

### `processo` (`stdlib/processo.neb`)

neblib 0.1.0 — processo: rodar comandos externos sem shell (Tier 2, desde 0.1.0) O executor nativo roda o programa direto (sem interprete de comandos); falha de spawn levanta "Erro de Processo".

#### classe `ResultadoProcesso`

Resultado de executar_processo: codigo (inteiro ou nulo se morto por sinal), saida e erro_texto.

- `construtor(codigo: inteiro ou nulo, saida: texto, erro_texto: texto)`
- `sucesso() -> booleano` — Código de saída == 0.
- `texto() -> texto`

#### classe `Processo`

Execução de comandos externos sem shell (seguro por construção).

- `estático executar(comando: texto, args: lista = []) -> ResultadoProcesso` — Roda comando com args e espera terminar (sem timeout na v1). Erro de Processo se não achar o programa.
- `estático existe(comando: texto) -> booleano` — O comando está no PATH?

### `tempo` (`stdlib/tempo.neb`)

neblib 0.1.0 — tempo: instantes, duracoes e datas (Tier 2, desde 0.1.0) O relogio e nativo (agora_millis/monotonico_millis); datas sao UTC.

#### classe `Duracao`

Duração em milissegundos.

- `construtor(millis: inteiro)`
- `estático de_segundos(s: numero) -> Duracao` — Duração de s segundos.
- `estático de_minutos(s: numero) -> Duracao`
- `estático de_horas(h: numero) -> Duracao`
- `millis() -> inteiro`
- `segundos() -> real` — Duração em segundos (real).
- `somar(outra: Duracao) -> Duracao` — Soma de durações.
- `texto() -> texto`

#### classe `Instante`

Instante no tempo (milissegundos desde a época Unix).

- `construtor(millis: inteiro)`
- `estático agora() -> Instante` — O instante atual pelo relógio do sistema.
- `millis() -> inteiro`
- `adicionar(duracao: Duracao) -> Instante` — Instante deslocado pela duração.
- `diferenca(alvo: Instante) -> Duracao` — Duração entre dois instantes (este - alvo).
- `antes_de(alvo: Instante) -> booleano`
- `depois_de(alvo: Instante) -> booleano`
- `igual_a(alvo: Instante) -> booleano`
- `data_hora() -> DataHora` — Converte para data/hora civil UTC.
- `texto() -> texto`

#### classe `DataHora`

Data/hora civil (UTC) derivada de millis desde a epoca Unix. Data/hora civil UTC (ano, mes, dia, hora, minuto, segundo).

- `construtor(ano: inteiro, mes: inteiro, dia: inteiro, hora: inteiro, minuto: inteiro, segundo: inteiro)`
- `estático agora() -> DataHora`
- `estático de_millis(ms: inteiro) -> DataHora` — Converte millis desde a época (precisa ser >= 0).
- `para_millis() -> inteiro` — Reconverte para millis desde a época.
- `texto() -> texto`

#### classe `Tempo`

Acesso rápido ao relógio: agora, monotonico, esperar e dormir.

- `estático agora() -> Instante`
- `estático monotonico() -> inteiro`
- `estático esperar(ms: inteiro) -> nulo` — Dorme por ms milissegundos (negativo vira 0).
- `estático dormir(duracao: Duracao) -> nulo` — Dorme por uma Duracao.

### `aleatorio` (`stdlib/aleatorio.neb`)

neblib 0.1.0 — aleatorio: PRNG com semente e UUID (Tier 2, desde 0.1.0) Gerador: LCG modulo 2^31 (multiplicacao cabe em i64, sem estouro). Qualidade estatistica modesta — para jogos/sorteios, nao para seguranca.

#### classe `Gerador`

PRNG LCG mod 2^31 com semente (determinístico; não é cripto).

- `construtor(semente: inteiro = 0)`
- `inteiro_ate(limite: inteiro) -> inteiro` — Inteiro em [0, limite). Erro de Valor se limite <= 0.
- `inteiro_entre(a: inteiro, b: inteiro) -> inteiro` — Inteiro em [a, b] inclusivo.
- `real() -> real` — Real em [0, 1).
- `numero(a: numero, b: numero) -> real` — Real em [a, b).
- `escolher(lista: lista) -> qualquer` — Elemento aleatório da lista. Erro de Valor se vazia.
- `embaralhar(lista: lista) -> lista` — Cópia embaralhada (Fisher-Yates); a original não muda.

#### classe `Uuid`

UUID textual (36 caracteres com hífens).

- `construtor(texto_uuid: texto)`
- `estático novo(gerador: Gerador? = nulo) -> Uuid` — Gera um UUID: do sistema (bytes_aleatorios) ou do Gerador dado (determinístico).
- `texto() -> texto`
- `igual_a(alvo: Uuid) -> booleano` — Mesmo texto de UUID.

## Tier 3 — utilitários de programa

### `log` (`stdlib/log.neb`)

neblib 0.1.0 — log: registro por nivel (Tier 3, desde 0.1.0)

#### enum `NivelDeLog`

Níveis de log: DEBUG < INFO < AVISO < ERRO.

Valores: `DEBUG`, `INFO`, `AVISO`, `ERRO`.

#### classe `Logger`

Logger por nível mínimo e destino ("saida" ou "erro").

- `construtor(nivel_minimo: NivelDeLog = NivelDeLog.INFO, destino: texto = "saida")`
- `logar(nivel: NivelDeLog, mensagem: texto) -> Logger` — Registra se nivel >= nível mínimo, no formato [NIVEL] mensagem.
- `debug(mensagem: texto) -> Logger` — Registra em nível DEBUG.
- `info(mensagem: texto) -> Logger` — Registra em nível INFO.
- `aviso(mensagem: texto) -> Logger` — Registra em nível AVISO.
- `erro(mensagem: texto) -> Logger` — Registra em nível ERRO.

### `cli` (`stdlib/cli.neb`)

neblib 0.1.0 — cli: analise de argumentos de linha de comando (Tier 3, desde 0.1.0) Formas aceitas: --nome valor, --nome=valor, --flag (sem valor).

#### classe `Opcao`

Uma opção de linha de comando: nome, flag (sem valor) ou valor com padrão.

- `construtor(nome: texto, eh_flag: booleano = falso, padrao: qualquer = nulo)`

#### classe `ParserDeArgumentos`

Analisa argumentos longos --nome valor / --nome=valor / --flag.

- `construtor(opcoes: lista)`
- `analisar(args: lista) -> ParserDeArgumentos` — Processa args (lista de textos), aplicando padrões. Erro de Valor em opção desconhecida ou valor faltando.
- `valor(nome: texto) -> qualquer` — Valor final da opção (ou o padrão).
- `tem(nome: texto) -> booleano` — A opção foi fornecida ou tem padrão definido.

### `bench` (`stdlib/bench.neb`)

neblib 0.1.0 — bench: cronometro e medicao de repeticoes (Tier 3, desde 0.1.0)

#### classe `ResultadoBench`

Resultado de uma medição: nome, iterações e tempo total (ms).

- `construtor(nome: texto, iteracoes: inteiro, tempo_ms: inteiro)`
- `tempo_por_iteracao() -> real` — Milissegundos por iteração (0 se nenhuma).
- `texto() -> texto`

#### classe `Cronometro`

Cronômetro monotonico e medição de repetição de uma função.

- `construtor()`
- `iniciar() -> Cronometro` — Zera o cronômetro. Devolve o próprio cronômetro.
- `decorrido() -> Duracao` — Tempo desde iniciar(). Erro de Valor se não iniciou.
- `encerrar() -> Duracao`
- `medir(nome: texto, iteracoes: inteiro, f: função) -> ResultadoBench` — Mede `f` repetido `iteracoes` vezes (tempo total em milissegundos). Chama f() iteracoes vezes medindo o total.

### `diff` (`stdlib/diff.neb`)

neblib 0.1.0 — diff: diferenca de linhas via LCS (Tier 3, desde 0.1.0) Listas de linhas (textos); para arquivos grandes o O(n*m) pesa — v1 simples.

#### classe `Diferenca`

Diff de linhas via LCS. Custa O(n*m) — indicado para arquivos pequenos.

- `estático comparar_linhas(antes: lista, depois: lista) -> lista` — Hunks {tipo: igual|removido|adicionado, linha_antes, linha_depois, texto}.
- `estático formatar(hunks: lista) -> texto` — Texto unificado simples: '  ' igual, '- ' removido, '+ ' adicionado.

## Tier 4 — formatos e dados

### `regex` (`stdlib/regex.neb`)

neblib 0.1.0 — regex: expressoes regulares sobre o nucleo nativo (Tier 4, desde 0.1.0) Padrao invalido levanta "Erro de Valor" na construcao.

#### classe `Casamento`

Um casamento de regex: inicio, fim, texto e grupos (grupo 0 = casamento todo).

- `construtor(dados: dicionário)`
- `grupo(n: inteiro = 0) -> texto?` — Texto do grupo n, ou nulo se o grupo não participou.
- `todos_grupos() -> lista` — Todos os grupos (0..n), com nulo nos que não participaram.

#### classe `Regex`

Expressão regular compilada (validada na construção).

- `construtor(padrao: texto)`
- `testar(texto: texto) -> booleano` — O padrão casa em algum lugar do texto?
- `buscar(texto: texto) -> Casamento?` — Primeiro casamento, ou nulo.
- `buscar_todas(texto: texto) -> lista` — Todos os casamentos não sobrepostos (lista de Casamento).
- `substituir(texto: texto, reposicao: texto) -> texto` — Substitui todos os casamentos (use $1, $2… na reposição).

### `url` (`stdlib/url.neb`)

neblib 0.1.0 — url: enderecos (Tier 4, desde 0.1.0) Analise simples esquema://host[:porta]/caminho?consulta#fragmento (sem codificacao percentual: o texto e preservado como veio).

#### classe `Endereco`

URL analisada: esquema, host, porta, caminho, consulta (dict) e fragmento.

- `construtor(esquema: texto, host: texto, porta: inteiro ou nulo, caminho: texto, consulta: dicionário, fragmento: texto ou nulo)`
- `estático de_texto(s: texto) -> Endereco` — Analisa esquema://host[:porta]/caminho?consulta#fragmento. Erro de Valor sem esquema.
- `parametro(nome: texto, padrao: qualquer = nulo) -> qualquer` — Parâmetro da query ou padrao se ausente.
- `texto() -> texto` — Reconstrói a URL (sem encoding percentual — preserva o texto).

### `hash` (`stdlib/hash.neb`)

neblib 0.1.0 — hash: SHA-256 e FNV-1a 32 em Nebula (Tier 4, desde 0.1.0) Incremental: acumula os bytes e finaliza sobre o todo (simples e correto).

#### classe `Hasher`

Hash incremental: acumula dados e finaliza em hex (sha256 ou fnv1a de 32 bits).

- `construtor(algoritmo: texto = "sha256")`
- `atualizar(dados: qualquer) -> Hasher` — Acumula texto (UTF-8), Bytes ou lista de bytes.
- `finalizar_hex() -> texto` — Hex digest minúsculo do algoritmo escolhido.
- `estático sha256(s: texto) -> texto` — SHA-256 de um texto, direto.
- `estático fnv1a(s: texto) -> texto` — FNV-1a 32 bits de um texto, direto.

### `csv` (`stdlib/csv.neb`)

neblib 0.1.0 — csv: leitura e escrita de CSV (Tier 4, desde 0.1.0) Aspas duplas escapam com duas aspas; fim de linha \n ou \r\n.

#### classe `LeitorCsv`

Lê CSV (aspas escapam com aspas duplicadas; \n ou \r\n).

- `construtor(texto: texto, separador: texto = ", ")`
- `ler_linha() -> lista?` — Próxima linha como lista, ou nulo no fim.
- `ler_todas() -> lista` — Todas as linhas restantes.
- `cabecalho() -> lista?` — Primeira linha como cabeçalho (consome a linha).
- `linhas_como_dicts() -> lista` — Linhas restantes como dicts usando o cabeçalho como chaves.

#### classe `EscritorCsv`

Escreve CSV com escape automático de aspas/separador/quebras.

- `construtor(separador: texto = ", ")`
- `adicionar_linha(campos: lista) -> EscritorCsv` — Acrescenta uma linha formatando cada campo.
- `adicionar_dict(dict: dicionário, colunas: lista) -> EscritorCsv` — Acrescenta linha com os valores das colunas na ordem dada (ausente = vazio).
- `texto() -> texto` — CSV completo, linhas separadas por \n com quebra final ("" se vazio).

### `json` (`stdlib/json.neb`)

neblib 0.1.0 — json: analisar e gerar JSON (Tier 4, desde 0.1.0) Parser completo (objetos, listas, strings com \uXXXX, numeros, literais) em Nebula puro. Erros sao "Erro de Valor" com a posicao.

#### classe `Json`

JSON completo em Nebula puro: analisar (parser) e texto_de (gerador compacto).

- `estático analisar(s: texto) -> qualquer` — Lê JSON para dict/lista/texto/número/booleano/nulo. Erro de Valor com posição.
- `estático texto_de(v: qualquer) -> texto` — Serializa compacto ({} / []). Erro de Valor em tipo não suportado.

### `toml` (`stdlib/toml.neb`)

neblib 0.1.0 — toml: subconjunto de TOML (Tier 4, desde 0.1.0) Suporta: comentarios #, chaves = valores, secoes [a] e [a.b], strings basicas e literais, inteiros, reais, booleanos, listas e dicts inline (um nivel de aninhamento prático). Datas ficam como texto.

#### classe `Toml`

Subconjunto de TOML: comentários, chave = valor, seções [a.b], strings, números, booleanos, listas e dicts inline.

- `estático analisar(s: texto) -> dicionário` — Analisa o texto TOML para dict aninhado.
- `estático texto_de(d: dicionário) -> texto` — Serializa dict (escalares primeiro, depois seções em ordem).

### `compressao` (`stdlib/compressao.neb`)

neblib 0.1.0 — compressao: zlib sobre Bytes (Tier 4, desde 0.1.0) O nucleo DEFLATE e nativo (flate2 puro-Rust); aqui so a fachada.

#### classe `Compressao`

Compressão zlib sobre Bytes/listas (núcleo flate2 no nativo).

- `estático comprimir_bytes(entrada: Bytes ou lista) -> Bytes` — Comprime bytes.
- `estático descomprimir_bytes(entrada: Bytes ou lista) -> Bytes` — Descomprime; Erro de Valor se os dados forem inválidos.
- `estático comprimir_texto(s: texto) -> Bytes` — Comprime os códigos dos caracteres de s (<= 255).
- `estático descomprimir_texto(entrada: Bytes ou lista) -> texto` — Descomprime e converte pelos códigos para texto.

### `serializacao` (`stdlib/serializacao.neb`)

neblib 0.1.0 — serializacao: formato binario de valores (Tier 4, desde 0.1.0) Tags: 0 nulo, 1 falso, 2 verdadeiro, 3 inteiro (zigzag+varint), 4 real (8 bytes IEEE754 bits), 5 texto (varint len + utf8), 6 lista (varint n + itens), 7 dicionario (varint n + pares chave/valor).

#### classe `Serializacao`

Serialização binária de valores (null/bool/inteiro zigzag/real/texto/lista/dict).

- `estático serializar(valor: qualquer) -> Bytes` — Codifica o valor; instâncias não são suportadas (Erro de Valor).
- `estático desserializar(entrada: Bytes ou lista) -> qualquer` — Decodifica; Erro de Valor em dados truncados/tag desconhecida/bytes extras.

## Stage 11 — matriz, janela, jogo e GUI

### `matrizd` (`stdlib/matrizd.neb`)

neblib 0.1.0 — matrizd: matriz densa 2D (Stage 11.1, desde 0.1.0) Núcleo em Nebula sobre lista de listas de números. Sem dtype explícito: inteiros ficam inteiros, mistura vira real (semântica da linguagem). Broadcasting mínimo: dimensões iguais, ou uma delas 1, ou escalar.

#### classe `MatrizDensa`

Matriz densa 2D (lista de listas de números). Broadcasting mínimo; reduções com eixo; Gauss-Jordan para inversa/solver.

- `construtor(linhas: lista)`
- `estático de_lista(listas: lista) -> MatrizDensa`
- `estático zeros(nlinhas: inteiro, ncolunas: inteiro) -> MatrizDensa` — Matriz preenchida com 0.
- `estático uns(nlinhas: inteiro, ncolunas: inteiro) -> MatrizDensa` — Matriz preenchida com 1.
- `estático identidade(n: inteiro) -> MatrizDensa` — Matriz identidade n x n.
- `estático arange(inicio: numero, final: numero, passo: numero = 1) -> MatrizDensa` — 1 x n: inicio, inicio+passo, ... < fim (como o arange, mas 2D). Linha 1 x n: inicio, +passo, ... < final.
- `estático linspace(inicio: numero, final: numero, n: inteiro) -> MatrizDensa` — 1 x n: n valores igualmente espaçados de inicio a fim (reais). Linha 1 x n igualmente espaçada de inicio a final (reais).
- `estático aleatoria(nlinhas: inteiro, ncolunas: inteiro, gerador: Gerador? = nulo) -> MatrizDensa` — Reais em [0, 1) do Gerador dado (ou um novo).
- `nlinhas() -> inteiro`
- `ncolunas() -> inteiro`
- `forma() -> lista` — [linhas, colunas].
- `obter(i: inteiro, j: inteiro) -> qualquer` — Elemento (i, j). Erro de Índice fora da matriz.
- `definir(i: inteiro, j: inteiro, v: qualquer) -> MatrizDensa` — Define o elemento (i, j). Devolve a matriz.
- `para_lista() -> lista` — Cópia como lista de listas.
- `para_real() -> MatrizDensa`
- `para_inteiro() -> MatrizDensa`
- `fatia(ini_l: inteiro, fim_l: inteiro, ini_c: inteiro, fim_c: inteiro) -> MatrizDensa` — Fatiamento [ini_l, fim_l) x [ini_c, fim_c), indices negativos do fim. Submatriz [ini_l, fim_l) x [ini_c, fim_c); negativos contam do fim.
- `reshape(nlinhas2: inteiro, ncolunas2: inteiro) -> MatrizDensa` — Remonta com outra forma (mesmo total de elementos).
- `transpor() -> MatrizDensa` — Troca linhas por colunas.
- `concatenar(alvo: MatrizDensa, eixo: inteiro = 0) -> MatrizDensa` — Junta com alvo no eixo 0 (linhas) ou 1 (colunas).
- `estático empilhar(matrizes: lista, eixo: inteiro = 0) -> MatrizDensa` — Empilha várias matrizes concatenando em sequência.
- `somar(alvo: qualquer) -> MatrizDensa` — Soma elemento a elemento (matriz com broadcasting mínimo ou escalar).
- `subtrair(alvo: qualquer) -> MatrizDensa`
- `multiplicar(alvo: qualquer) -> MatrizDensa`
- `divide(alvo: qualquer) -> MatrizDensa`
- `maior_que(alvo: qualquer) -> MatrizDensa`
- `menor_que(alvo: qualquer) -> MatrizDensa`
- `maior_ou_igual(alvo: qualquer) -> MatrizDensa`
- `menor_ou_igual(alvo: qualquer) -> MatrizDensa`
- `igual_a(alvo: qualquer) -> MatrizDensa`
- `diferente_de(alvo: qualquer) -> MatrizDensa`
- `multiplicar_matriz(alvo: MatrizDensa) -> MatrizDensa` — Produto matricial clássico (colunas desta = linhas da outra).
- `selecionar_mascara(mascara: MatrizDensa) -> lista` — Elementos onde a máscara booleana (mesma forma) é verdadeira, em ordem.
- `soma(eixo: inteiro? = nulo) -> qualquer` — Soma total (nulo) ou por eixo: 0 vira linha, 1 vira coluna.
- `media(eixo: inteiro? = nulo) -> qualquer` — Média (real), total ou por eixo.
- `minimo(eixo: inteiro? = nulo) -> qualquer` — Menor elemento, total ou por eixo.
- `maximo(eixo: inteiro? = nulo) -> qualquer` — Maior elemento, total ou por eixo.
- `variancia(eixo: inteiro? = nulo) -> qualquer` — Variância populacional (como numpy: /n).
- `desvio(eixo: inteiro? = nulo) -> qualquer` — Desvio padrão populacional.
- `argmin(eixo: inteiro? = nulo) -> qualquer` — Índice do menor: número plano (nulo) ou MatrizDensa por eixo.
- `argmax(eixo: inteiro? = nulo) -> qualquer` — Índice do maior: número plano (nulo) ou MatrizDensa por eixo.
- `ordenar(eixo: inteiro = 1) -> MatrizDensa` — Linhas (eixo 1) ou colunas (eixo 0) ordenadas crescente.
- `determinante() -> real` — Determinante por eliminação com pivoteamento parcial. Quadrada apenas.
- `inversa() -> MatrizDensa` — Inversa por Gauss-Jordan. Erro de Valor se singular.
- `resolver(b: lista) -> lista` — Resolve A x = b (via inversa). Devolve lista de reais.
- `norma() -> real` — Norma de Frobenius (sqrt da soma dos quadrados).
- `para_bytes() -> Bytes` — Formato: [linhas u32be][colunas u32be][doubles BE...].
- `estático de_bytes(entrada: Bytes ou lista) -> MatrizDensa` — Reconstrói de para_bytes (valida o tamanho).
- `estático ler_csv(caminho: texto) -> MatrizDensa` — Lê CSV (células viram inteiro/real/texto).
- `escrever_csv(caminho: texto) -> MatrizDensa` — Escreve a matriz como CSV. Devolve a matriz.
- `estruturalmente_igual(alvo: MatrizDensa) -> booleano` — Mesma forma e mesmos elementos.
- `texto() -> texto`

### `janela` (`stdlib/janela.neb`)

neblib 0.1.0 — janela: janela, eventos e canvas de pixels (Stage 11.2, desde 0.1.0) Fachada Nebula sobre o objeto opaco nativo (Win32). Eventos sao devolvidos por sondagem com timeout: esperar_evento(ms) nunca bloqueia alem de ms.

#### classe `Evento`

Evento da janela: tipo (tecla, solte, mouse_mover, mouse_botao, redimensionar, fechar), tecla, x, y, botao e pressionado.

- `construtor(tipo: texto, tecla: texto ou nulo = nulo, x: inteiro = 0, y: inteiro = 0, botao: texto ou nulo = nulo, pressionado: booleano = falso)`
- `texto() -> texto`

#### classe `Janela`

Janela nativa (Win32) com canvas de pixels por software. Eventos por sondagem com timeout.

- `construtor(largura: inteiro, altura: inteiro, titulo: texto = "Nebula")` — Cria e mostra a janela. Erro de Processo se não conseguir.
- `fechar() -> Janela` — Fecha a janela e libera os recursos.
- `esta_aberta() -> booleano` — A janela continua aberta?
- `largura() -> inteiro`
- `altura() -> inteiro`
- `redimensionar(largura: inteiro, altura: inteiro)` — Redimensiona o BUFFER lógico (preserva a interseção) e ajusta a janela para a área-cliente casar. Maximizar manualmente não muda o buffer: mostrar estica para preencher e o mouse volta para lógicas.
- `mostrar() -> Janela` — Desenha o buffer de pixels na janela (BitBlt).
- `esperar_evento(ms: inteiro = 16) -> Evento?` — Devolve Evento ou nulo apos `ms` milissegundos (padrao 16 ≈ 60fps). Espera até ms por um evento; nulo se expirar. Nunca bloqueia além de ms.
- `tecla_pressionada(nome: texto) -> booleano` — Verdadeiro só no quadro em que a tecla passou de solta para pressionada. Teclas só contam com a janela focada (em primeiro plano). Borda: verdadeiro só no quadro em que a tecla foi de solta para pressionada. Nomes: "a"-"z", "0"-"9", "espaço", "enter", "escape", "cima", "baixo", "esquerda", "direita", "shift", "control", "alt", "tab", "voltar".
- `tecla_esta_pressionada(nome: texto) -> booleano` — Verdadeiro enquanto a tecla estiver pressionada (nível). Só com foco. Nível: verdadeiro enquanto a tecla estiver pressionada.
- `mouse_x() -> inteiro` — X do mouse relativo à janela.
- `mouse_y() -> inteiro` — Y do mouse relativo à janela.
- `mouse_botao_pressionado(botao: texto) -> booleano` — Botão pressionado agora ("esquerda", "direita" ou "meio").
- `definir_pixel(x: inteiro, y: inteiro, cor: inteiro) -> Janela` — Define o pixel (cor 0xRRGGBB). Erro de Índice fora da janela.
- `obter_pixel(x: inteiro, y: inteiro) -> inteiro` — Cor do pixel (0xRRGGBB).
- `limpar(cor: inteiro) -> Janela` — Preenche o canvas inteiro com a cor.
- `retangulo_preenchido(x: inteiro, y: inteiro, larg: inteiro, alt: inteiro, cor: inteiro) -> Janela` — Retângulo cheio com recorte nas bordas.
- `desenhar_imagem(caminho: texto, x: inteiro, y: inteiro) -> Janela` — Desenha PNG/JPEG do caminho em (x, y), recortado. Erro de Arquivo/Valor se falhar.
- `desenhar_texto_escalado(x: inteiro, y: inteiro, texto: texto, cor: inteiro, escala: inteiro) -> Janela` — Texto na fonte bitmap 5x7 embutida, com escala (cada pixel vira escala x escala).
- `desenhar_texto(x: inteiro, y: inteiro, texto: texto, cor: inteiro) -> Janela` — Texto na fonte bitmap 5x7 embutida (A-Z, 0-9 e pontuacao basica). Desenha texto na fonte bitmap 5x7 embutida (A-Z, 0-9 e pontuação básica; \n quebra a linha).

### `jogo` (`stdlib/jogo.neb`)

neblib 0.1.0 — jogo: camada de jogo sobre janela (Stage 11.3, desde 0.1.0) Loop de passo fixo, superficies, sprites/grupos e colisoes por retangulo. Som fica para uma feature opcional futura (fora desta versao).

#### classe `Relogio`

Relógio de jogo: tick() limita o FPS dormindo o resto do quadro.

- `construtor(fps: inteiro = 60)`
- `tick() -> inteiro` — Fecha o quadro: dorme o restante e devolve o delta em ms.
- `tempo() -> inteiro` — Ms desde a criação do relógio.

#### classe `Retangulo`

Retângulo x/y/largura/altura com interseção e ponto.

- `construtor(x: inteiro, y: inteiro, largura: inteiro, altura: inteiro)`
- `mover(dx: inteiro, dy: inteiro) -> Retangulo` — Desloca o retângulo. Devolve o próprio.
- `direita() -> inteiro`
- `baixo() -> inteiro`
- `centro() -> lista` — [x + largura/2, y + altura/2] (inteiros).
- `contem_ponto(px: inteiro, py: inteiro) -> booleano` — O ponto está dentro do retângulo?
- `intersecta(alvo: Retangulo) -> booleano` — Sobrepõe o alvo (AABB, bordas não contam)?
- `texto() -> texto`

#### classe `Superficie`

Fachada de desenho sobre uma Janela (pixels, formas, texto, imagem, blit).

- `construtor(janela: Janela)`
- `janela() -> Janela`
- `desenhar_pixel(x: inteiro, y: inteiro, cor: inteiro) -> Superficie`
- `desenhar_retangulo(x: inteiro, y: inteiro, larg: inteiro, alt: inteiro, cor: inteiro) -> Superficie`
- `desenhar_circulo(cx: inteiro, cy: inteiro, raio: inteiro, cor: inteiro) -> Superficie` — Círculo cheio por varredura de pixels.
- `desenhar_linha(x0: inteiro, y0: inteiro, x1: inteiro, y1: inteiro, cor: inteiro) -> Superficie` — Linha de Bresenham entre os pontos.
- `desenhar_poligono(pontos: lista, cor: inteiro) -> Superficie` — Contorno do polígono (lista de [x, y]) ligando os vértices.
- `desenhar_texto(x: inteiro, y: inteiro, texto: texto, cor: inteiro) -> Superficie`
- `desenhar_texto_escalado(x: inteiro, y: inteiro, texto: texto, cor: inteiro, escala: inteiro) -> Superficie`
- `desenhar_imagem(caminho: texto, x: inteiro, y: inteiro) -> Superficie`
- `blit(origem: Superficie, x: inteiro, y: inteiro) -> Superficie` — Copia os pixels de `origem` (outra Superficie) para ca, deslocados. Copia os pixels de outra Superficie para cá, deslocados.

#### classe `Sprite`

Base de sprite: retângulo + atualizar/desenhar vazios para sobrescrever.

- `construtor(retangulo: Retangulo)`
- `retangulo() -> Retangulo` — O retângulo do sprite.
- `atualizar(dt: inteiro) -> Sprite`
- `desenhar(superficie: Superficie) -> Sprite`

#### classe `Grupo`

Coleção de sprites com atualizar/desenhar em lote e colisões entre grupos.

- `construtor()`
- `adicionar(sprite: Sprite) -> Grupo` — Adiciona um sprite.
- `remover(sprite: Sprite) -> booleano`
- `tamanho() -> inteiro`
- `sprites() -> lista`
- `atualizar(dt: inteiro) -> Grupo` — Chama atualizar(dt) de cada sprite, em ordem.
- `desenhar(superficie: Superficie) -> Grupo` — Chama desenhar(superficie) de cada sprite, em ordem.
- `estático colisoes(grupo_a: Grupo, grupo_b: Grupo) -> lista` — Pares [a, b] cujos retângulos se intersectam.

#### classe `LacoDeJogo`

Loop principal de passo fixo: eventos, atualizar(dt), desenhar(sup), mostrar.

- `estático executar(janela: Janela, atualizar: função, desenhar: função, fps: inteiro = 60) -> nulo` — Loop principal: esvazia eventos (fechar encerra), chama atualizar(dt) e desenhar(superficie) a cada frame no ritmo de `fps`. Roda até a janela fechar. atualizar recebe dt em ms; desenhar recebe a Superficie.

### `gui` (`stdlib/gui.neb`)

neblib 0.1.0 — gui: widgets sobre janela (Stage 11.4, desde 0.1.0) Rotulo, Botao, EntradaTexto, CaixaSelecao e paineis Linha/Coluna/Painel. Widgets tem campos x/y publicos, desenhar(sup) e processar_evento(ev).

#### classe `Rotulo`

Texto fixo na tela.

- `construtor(texto, x = 0, y = 0, cor = 16777215)`
- `largura()`
- `desenhar(sup)`
- `processar_evento(ev)`

#### classe `Botao`

Botão retangular: clique (mouse_botao dentro) chama ao_clicar().

- `construtor(texto, x, y, largura, altura, ao_clicar, cor = 5658198)`
- `largura()`
- `processar_evento(ev)` — Consome o evento se o clique for dentro do botão.
- `desenhar(sup)`

#### classe `EntradaTexto`

Caixa de texto editável: clique ativa; letras digitam, voltar apaga.

- `construtor(x, y, largura, placeholder = "")`
- `largura()`
- `processar_evento(ev)`
- `desenhar(sup)`

#### classe `CaixaSelecao`

Caixinha marcada/desmarcada com rótulo, alterna no clique.

- `construtor(x, y, rotulo = "", marcado = falso)`
- `largura()`
- `processar_evento(ev)`
- `desenhar(sup)`

#### classe `Painel`

Container genérico: desenha e repassa eventos aos filhos em ordem.

- `construtor(x = 0, y = 0)`
- `adicionar(widget)`
- `filhos()`
- `processar_evento(ev)`
- `desenhar(sup)`

#### classe `Linha`

Painel horizontal: posiciona os filhos lado a lado com espaçamento.

- `construtor(x, y, espacamento = 8)`
- `adicionar(widget)`
- `processar_evento(ev)`
- `desenhar(sup)`

#### classe `Coluna`

Painel vertical: posiciona os filhos um abaixo do outro (passo fixo de 28 + espaçamento).

- `construtor(x, y, espacamento = 8)`
- `adicionar(widget)`
- `processar_evento(ev)`
- `desenhar(sup)`

