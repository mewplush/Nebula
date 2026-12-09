# Builtins de Nebula

As funções globais nativas do interpretador (`nebrt::builtins`), com
assinatura e descrição. Este arquivo é **gerado** do registro
`native_specs()` — a mesma fonte que o LSP usa para hover e completion —
então assinatura aqui é assinatura no editor. Não edite à mão: mude a spec.

Para código novo, prefira as classes da biblioteca padrão
(`Texto`, `Matematica`, `Colecoes`, `Arquivos`, `Tempo`, ... — veja
[TUTORIAL.md](TUTORIAL.md) §11 e as convenções em [DESIGN.md](DESIGN.md)):
os builtins são o núcleo sobre o qual elas são construídas, e continuam
disponíveis como globais por compatibilidade e infraestrutura.

Convenção de erros: argumento de tipo errado é erro imediato; falha de
operação (arquivo, conversão, domínio) levanta erro nomeado de
mensagem. "Não achei" devolve `-1`, `falso` ou `nulo` conforme a doc.

## Saída, entrada e conversão

| Função | Descrição |
| --- | --- |
| `falar(valores...)` | Imprime os valores separados por espaço, com quebra de linha. Retorna nulo. |
| `mostrar(valores...)` | Igual a falar(). |
| `escrever(valores...)` | Imprime sem quebra de linha. |
| `escrever_erro(texto)` | Escreve texto na saída de erro, sem quebra de linha. |
| `entrada() -> texto?` | Lê uma linha do stdin (sem a quebra); nulo no fim da entrada (EOF). |
| `entrada_bytes(n) -> lista` | Lê até n bytes do stdin como lista de inteiros 0..255 (menos no EOF). |
| `tipo(valor) -> texto` | Nome do tipo do valor em português (ex.: "número", "lista", nome da classe). |
| `tamanho(valor) -> inteiro` | Número de elementos/caracteres de texto, lista ou dicionário. |
| `len(valor) -> inteiro` | Alias de tamanho(). |
| `inteiro(valor) -> inteiro` | Converte para inteiro (trunca reais; lê strings decimais). |
| `texto(valor) -> texto` | Representação em texto do valor. |
| `str(valor) -> texto` | Alias de texto(). |
| `numero(valor) -> numero` | Converte para número (inteiro ou real). |
| `real(valor) -> real` | Converte para real. |
| `formatar(modelo, valores...) -> texto` | Substitui {0}/{1}/{} sequenciais pelos valores. |

## Texto

| Função | Descrição |
| --- | --- |
| `dividir(texto, separador) -> lista` | Divide o texto pelo separador (vazio = caracteres). |
| `picotar(texto, separador) -> lista` | Alias de dividir(). |
| `juntar(partes, separador) -> texto` | Junta textos com o separador entre eles. |
| `limpar(texto) -> texto` | Remove espaços das pontas do texto. |
| `substituir(texto, antes, depois) -> texto` | Substitui todas as ocorrências. |
| `começa_com(texto, prefixo) -> booleano` | Verdadeiro se o texto começa com o prefixo. |
| `comeca_com(texto, prefixo) -> booleano` | Alias sem acento de começa_com(). |
| `termina_com(texto, sufixo) -> booleano` | Verdadeiro se o texto termina com o sufixo. |
| `encontrar(texto, trecho) -> inteiro` | Índice (em caracteres) da primeira ocorrência, ou -1. |
| `subtexto(texto, inicio, fim?) -> texto` | Trecho [inicio, fim) em caracteres; negativos contam do fim. |
| `codigo_char(texto) -> inteiro` | Código Unicode do primeiro caractere. |
| `ord(texto) -> inteiro` | Alias de codigo_char(). |
| `caractere(codigo) -> texto` | Caractere de 1 letra a partir do código inteiro. |
| `chr(codigo) -> texto` | Alias de caractere(). |
| `maiusculo(texto) -> texto` | Texto em maiúsculas. |
| `minusculo(texto) -> texto` | Texto em minúsculas. |

## Matemática

| Função | Descrição |
| --- | --- |
| `piso(numero) -> inteiro` | Maior inteiro <= x. |
| `teto(numero) -> inteiro` | Menor inteiro >= x. |
| `arredondar(numero) -> inteiro` | Arredonda para o inteiro mais próximo. |
| `absoluto(numero) -> numero` | Valor absoluto. |
| `raiz_quadrada(numero) -> real` | Raiz quadrada (real). |
| `raiz(numero) -> real` | Alias de raiz_quadrada(). |
| `seno(x) -> real` | Seno (radianos). |
| `cosseno(x) -> real` | Cosseno (radianos). |
| `tangente(x) -> real` | Tangente (radianos). |
| `arco_seno(x) -> real` | Arco seno; x deve estar em [-1, 1]. |
| `arco_cosseno(x) -> real` | Arco cosseno; x deve estar em [-1, 1]. |
| `arco_tangente(x) -> real` | Arco tangente. |
| `logaritmo(x) -> real` | Logaritmo natural; x deve ser positivo. |
| `log10(x) -> real` | Logaritmo base 10; x deve ser positivo. |
| `exponencial(x) -> real` | e^x. |

## Bits

| Função | Descrição |
| --- | --- |
| `bit_e(a, b) -> inteiro` | E bit a bit. |
| `bit_ou(a, b) -> inteiro` | OU bit a bit. |
| `bit_ou_exclusivo(a, b) -> inteiro` | OU exclusivo (XOR) bit a bit. |
| `deslocar_esquerda(a, n) -> inteiro` | Desloca bits para a esquerda. |
| `deslocar_direita(a, n) -> inteiro` | Desloca bits para a direita. |

## Listas e dicionários

| Função | Descrição |
| --- | --- |
| `faixa(fim) | faixa(inicio, fim, passo) -> lista` | Lista de inteiros em faixa (com passo opcional). |
| `ordenar(lista) -> lista` | Cópia ordenada da lista (elementos comparáveis). |
| `fatiar(lista|texto, inicio, fim?) -> lista|texto` | Fatia [inicio, fim); negativos contam do fim. |
| `estourar(lista, indice = -1) -> qualquer` | Remove e devolve o elemento (o último, por padrão). |
| `pop(lista, indice = -1) -> qualquer` | Alias de estourar(). |
| `inserir(lista, indice, valor) -> nulo` | Insere valor na lista no índice (clampa às pontas). |
| `remover(lista, valor) -> booleano` | Remove a primeira ocorrência; verdadeiro se removeu. |
| `inverter(lista) -> lista` | Cópia invertida da lista. |
| `contem(lista, valor) -> booleano` | Verdadeiro se o valor está na lista. |
| `chaves(dicionario) -> lista` | Chaves do dicionário, em ordem de inserção. |
| `valores(dicionario) -> lista` | Valores do dicionário, em ordem de inserção. |
| `apagar(dicionario, chave) -> booleano` | Remove a chave; verdadeiro se existia. |

## Arquivos e diretórios

| Função | Descrição |
| --- | --- |
| `ler_arquivo(caminho) -> texto` | Lê o arquivo inteiro como texto. Erro de Arquivo se falhar. |
| `escrever_arquivo(caminho, texto) -> nulo` | Escreve (sobrescreve) o arquivo com o texto. |
| `anexar_arquivo(caminho, texto) -> nulo` | Anexa texto ao final do arquivo (cria se preciso). |
| `remover_arquivo(caminho) -> nulo` | Remove arquivo ou diretório vazio. |
| `renomear_arquivo(origem, destino) -> nulo` | Renomeia/mmove arquivo ou diretório. |
| `arquivo_existe(caminho) -> booleano` | Verdadeiro se o caminho existe. |
| `listar_diretorio(caminho) -> lista` | Nomes das entradas do diretório, ordenados. |
| `ler_bytes(caminho) -> lista` | Lê o arquivo como lista de inteiros 0..255. |
| `escrever_bytes(caminho, bytes) -> nulo` | Escreve a lista de inteiros 0..255 no arquivo. |
| `criar_diretorio(caminho) -> nulo` | Cria o diretório e ancestrais. |
| `remover_diretorio(caminho) -> nulo` | Remove o diretório e tudo dentro dele. |
| `eh_diretorio(caminho) -> booleano` | Verdadeiro se o caminho é um diretório. |
| `eh_arquivo(caminho) -> booleano` | Verdadeiro se o caminho é um arquivo. |
| `tamanho_arquivo(caminho) -> inteiro` | Tamanho do arquivo em bytes. |
| `data_modificacao(caminho) -> inteiro` | Segundos desde a época Unix da última modificação. |

## Sistema, ambiente e processos

| Função | Descrição |
| --- | --- |
| `argumentos() -> lista` | Argumentos da linha de comando do programa (sem o nome do executável/arquivo). |
| `variavel_ambiente(nome) -> texto?` | Valor da variável de ambiente ou nulo se não existir. |
| `ambiente(nome) -> texto?` | Alias de variavel_ambiente(). |
| `definir_variavel_ambiente(nome, valor) -> nulo` | Define (ou remove, se valor for nulo) a variável de ambiente do processo. |
| `diretorio_atual() -> texto` | Caminho absoluto do diretório de trabalho. |
| `sistema_operacional() -> texto` | "windows", "linux", "macos" ou outro nome do SO. |
| `arquitetura() -> texto` | Arquitetura da CPU (ex.: "x86_64"). |
| `sair(codigo = 0)` | Encerra o programa com o código dado. |
| `executar_processo(comando, argumentos) -> dicionário` | Roda o comando (sem shell) e devolve {codigo, saida, erro_texto}. Espere até terminar. |
| `comando_existe(nome) -> booleano` | Verdadeiro se o comando está no PATH. |

## Tempo

| Função | Descrição |
| --- | --- |
| `agora_millis() -> inteiro` | Milissegundos desde a época Unix (relógio do sistema). |
| `monotonico_millis() -> inteiro` | Milissegundos monotônicos (para medir durações). |
| `esperar_millis(ms) -> nulo` | Dorme por ms milissegundos. |

## Aleatoriedade

| Função | Descrição |
| --- | --- |
| `bytes_aleatorios(n) -> lista` | n bytes aleatórios do sistema operacional (0..255). |

## Regex, compressão e bits de reais

| Função | Descrição |
| --- | --- |
| `regex_compilar(padrão) -> booleano` | Valida o padrão (erro se inválido). |
| `regex_testar(padrão, texto) -> booleano` | Verdadeiro se o padrão casa em algum lugar do texto. |
| `regex_buscar(padrão, texto) -> dicionário?` | Primeiro casamento {inicio, fim, texto, grupos} ou nulo. |
| `regex_buscar_todas(padrão, texto) -> lista` | Todos os casamentos não sobrepostos. |
| `regex_substituir(padrão, texto, reposição) -> texto` | Substitui todos os casamentos (use $1, $2… na reposição). |
| `comprimir_bytes(bytes) -> lista` | Comprime com zlib; devolve lista de bytes. |
| `descomprimir_bytes(bytes) -> lista` | Descomprime zlib; erro se os dados forem inválidos. |
| `real_bits_bytes(x) -> lista` | Os 8 bytes (big-endian) da representação IEEE754 de x. |
| `real_de_bits(bytes) -> real` | Reconstrói o real dos 8 bytes big-endian. |

## Janela (uso interno — prefira a classe `Janela` de `janela.neb`)

| Função | Descrição |
| --- | --- |
| `janela_criar(título, largura, altura) -> Janela` | Cria a janela nativa (objeto opaco). Use a classe Janela de janela.neb. |
| `janela_membro(objeto, nome) -> função` | Acesso a método de objeto opaco (uso interno do nebforge). |
