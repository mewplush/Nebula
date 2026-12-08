# Stage 11.0 — desenho (matriz, janela, jogo) — SEM código

Decisões a aprovar antes de qualquer implementação 11.1+. Convenções:
`STYLE.md` (nomes PT, classes utilitárias, métodos estáticos com
`estático`, erros nomeados). Nada aqui muda a semântica da linguagem sem
decisão explícita (§3 da proposta do Stage 11).

## 1. `matriz` (11.1)

### API pública proposta (classe `Matriz` em `stdlib/matriz2.neb`? — nome abaixo)

Nome do arquivo/módulo: **`matriz`** colide com a classe `Matriz` de
`colecoes` (densa, esparsa por lista de listas). Proposta: o módulo novo
chama-se **`matrizd`** (matriz densa) com classe `MatrizDensa`, e a
`Matriz` atual de `colecoes` permanece compatibility. **Decisão D1.**

- Construção: `zeros(linhas, colunas)`, `uns(...)`, `identidade(n)`,
  `de_lista(listas)`, `arange(inicio, fim, passo=1)`,
  `linspace(inicio, fim, n)`, `aleatoria(linhas, colunas, gerador?)`.
- Forma/op: `forma()` → `[linhas, colunas]`, `reshape(l, c)`,
  `transpor()`, `concatenar(atras, eixo)`, `empilhar(matrizes, eixo)`.
- Acesso: `obter(i, j)`, `definir(i, j, v)`, `fatia(linhas, colunas)`
  com intervalos `[ini, fim)` e índices negativos (sem sintaxe nova —
  ver decisão D2), `para_lista()`, `de_lista` implícito no construtor.
- Matemática: `somar/subtrair/multiplicar/divide` elemento a elemento
  (com broadcasting D3), `multiplicar_matriz` (@), comparações
  elemento a elemento devolvendo matriz booleana, `mascara(selecionar)`
  com matriz booleana de mesma forma → lista plana.
- Reduções: `soma(eixo=nulo)`, `media`, `minimo`, `maximo`, `argmin`,
  `argmax`, `std`, `var` (eixo `nulo`=tudo, `0`=por coluna, `1`=por linha;
  nomes ASCII conforme STYLE).
- Álgebra linear: `determinante`, `inversa`, `resolver(A, b)`, `norma`
  via crate Rust pura (ver dependências).
- Ordenação: `ordenar(eixo)` (sort estável por linha/coluna).
- E/S: `ler_csv(caminho)`/`escrever_csv(caminho)` (sobre `csv.neb`) e
  binário `para_bytes()`/`de_bytes()` (formato próprio: cabeçalho
  linhas/colunas/tipo + doubles little-endian — documentado no código).

### Dtypes (decisão D4)

A linguagem tem `inteiro` (i64) e `real` (f64) como tipos distintos.
Proposta: **sem sistema de dtype separado** na v1 — a `MatrizDensa`
guarda lista de listas de números e o "dtype" é inferido: se todos os
elementos são inteiros, operações inteiras; mistura vira real
(padrão das listas/dicts atuais). `para_inteiro()`/`para_real()`
convertem explicitamente. Alternativa com dtype explícito
(`"i64"|"f64"|"bool"` na construção) fica para v2 se houver demanda —
custa checagem em toda operação.

### Broadcasting (decisão D3)

Numpy-like mínimo: formas idênticas; vetor-linha `[1, n]` contra
`[m, n]`; vetor-coluna `[m, 1]` contra `[m, n]`; escalar (número)
contra qualquer forma. Qualquer outra combinação →
`"Erro de Valor": Matriz: formas incompatíveis [a, b] e [c, d]`.
Sem broadcasting parcial de vetores 1-D genérico na v1.

### Indexação/fatiamento (decisão D2 — método vs sintaxe nova)

Opções:
- **A (recomendada): só métodos** — `obter(i,j)`, `fatia(...)`. Zero
  mudança de linguagem; casa com `STYLE.md`.
- B: sintaxe `m[i, j]` / `m[i:j]` nova — exige parser+resolver+IR+
  nativo+nebforge+LSP (checklist completo), benefício marginal sobre A.

Recomendação: **A**; B só se o autor pedir explicitamente.

### Nativo × Nebula e dependência

- Núcleo denso em **Nebula** sobre `colecoes.Matriz` (lista de listas):
  suficiente para correção; desempenho medido contra loops equivalentes
  no aceite (benchmark obrigatório, sem promessa de speedup).
- Álgebra linear (`det/inv/solve`): crate Rust pura — candidata
  **`nalgebra`** (puro Rust, sem C; ~centenas de KB no binário) OU
  implementação Gauss-Jordan em Nebula (mais lento, zero dependência).
  **Decisão D5** necessária (tamanho vs desempenho/simplicidade).
- Aleatoriedade semeada: reutiliza `Gerador` de `aleatorio.neb`.

### Testes (aceite 11.1)

Golden gerados **offline** por script Python+NumPy no ambiente de dev
(só o script depende de Python; a lib não), tolerância float definida
no script (ex.: 1e-9 relativo), casos: vazias, mismatch de forma,
NaN (propagação documentada), overflow i64 (erro atual da linguagem).

## 2. `janela` (11.2) — camada de janela/input

### API proposta (classe `Janela` + `Evento` em `stdlib/janela.neb`)

- `Janela( largura, altura, titulo )` — cria janela Win32 (v1 Windows).
- `esta_aberta()`, `fechar()`, `largura()`, `altura()`.
- `esperar_evento()` bloqueante **com timeout obrigatório**:
  `esperar_evento(ms)` devolve `Evento` ou `nulo` ao expirar — nunca
  bloqueia para sempre por construção da API quando `ms` é passado;
  `esperar_evento()` sem timeout existe mas a doc desaconselha.
- Eventos: `Evento { tipo: "tecla"|"solte"|"mouse_mover"|"mouse_botao"|"fechar"|"redimensionar", tecla, x, y, botao }`.
- Teclado/mouse: `tecla_pressionada(codigo)`, `mouse_x()/mouse_y()`,
  `mouse_botao_pressionado(botao)`.
- Canvas: `Janela` tem pixels software (buffer RGBA em lista/`Bytes`):
  `definir_pixel(x,y,cor)`, `obter_pixel(x,y)`, `mostrar()`,
  `limpar(cor)`, `retangulo_preenchido(x,y,w,h,cor)` mínimo.
- Texto: fonte bitmap embutida 5×7 em Nebula (tabela de pixels) —
  zero dependência, qualidade mínima aceitável para v1.
- Imagem: PNG/JPEG via crate pura — candidata **`image`** (puro Rust,
  decodificadores PNG/JPEG em Rust puro) — decisão D6 (tamanho).

### Plataforma e dependências (decisão D7)

- **Windows (v1):** Win32 via FFI direto (`extern "system"` para
  user32/gdi32 no Rust) — sem crate nova, sem C compiler para o
  *usuário*; o backend nativo já compila com Cranelift.
- **Linux:** precisa de X11 ou Wayland — biblioteca de sistema
  (`libX11`/`libxcb`) em build **e** runtime. Wayland compositors
  variam; X11 é o caminho curto. **Não implementar sem aprovação**;
  registrar como feature opcional `janela-x11`.
- **macOS:** AppKit via FFI/objc — trabalho separado, fora da v1.

### Nativo opaco

`Janela` precisa de handle opaco (HWND) → primeiro uso real do desenho
`NATIVE_MODULES.md` §4 (`Value::NativeObject`, tag 12, RuntimeTable v4).
Isso é pré-requisito de implementação (não só de desenho): métodos,
iteração não se aplica; `fechar` libera explicitamente e o drop do
objeto fecha se esquecerem (documentar).

## 3. `jogo` (11.3) — camada de jogo sobre `janela`

### API proposta (`stdlib/jogo.neb`)

- `Relogio`: `tick()` (limita FPS), `tempo()` (ms desde o início).
- `Superficie`: pixels + `desenhar_retangulo`, `desenhar_circulo`,
  `desenhar_linha`, `desenhar_poligono`, `desenhar_texto` (fonte da janela),
  `blit(origem, x, y)` — Superficie é o canvas da `Janela` embrulhado.
- `Retangulo`: `x, y, largura, altura`, `intersecta(alvo)`,
  `contem_ponto(x, y)`, `mover(dx, dy)`.
- `Grupo`: lista de sprites com `atualizar(dt)`, `desenhar(superficie)`,
  colisão por retângulo entre grupos.
- Loop fixo: `executar(loop_fixo)` com passo configurável (padrão
  16ms ≈ 60FPS), acumulação de tempo e `esperar(restante)` entre frames.
- Som: **opcional** (feature `jogo-som`): Windows `winmm` via FFI
  (beep/WAV simples) e macOS idem; Linux exigiria ALSA/Pulse —
  fora sem aprovação (D7 cobre).

### Demos do aceite viram os projetos finais (ver §5)

Pong = demo 11.3. Snake e platformer idem. Medir frame time real
(`Cronometro`) e reportar.

## 4. Como os nativos pesados embarcam (decisão D8 — a principal)

O executável = stub (runtime) + payload. Cada nativo novo (janela,
álgebra, imagem, som) cresce o stub para **todos** os programas, mesmo
os que não usam nada disso. Opções:

- **A. Stub único completo** (simples): todo mundo paga o tamanho.
  Hoje o stub release tem ~8 MB; `image`+`nalgebra`+janela somariam
  estimativa de +2–4 MB. Um binário só, zero fricção.
- **B. Dois stubs, `lite` e `full`** (médio): `neb build` escolhe pelo
  que o programa importa (imports detectados na compilação); stub lite
  sem janela/imagem/álgebra. Instalação carrega os dois; custo: dois
  artefatos para manter/testar, erro claro se faltar o full.
- **C. Packs opcionais sob demanda** (complexo): stubs por módulo
  baixados/instalados à parte — quebra "sem ferramentas externas" na
  prática e complica versão; **não recomendo**.

**Recomendação: A na v1 do Stage 11** (matriz-base é Nebula; janela é o
único peso real), migrando para B se o stub passar de ~15 MB ou se o
autor preferir instalações enxutas. Registrar os números medidos no
aceite 11.5.

## 5. Projetos finais de aceitação (pedidos pelo autor)

1. **Simulador de física 2D com GUI** — corpos/haréns, gravidade,
   colisão elástica com paredes/corpos, arrastar corpos com o mouse,
   pause/reset, sliders de gravidade. Depende de `janela` (+`jogo`
   para desenho de círculos/polígonos).
2. **Pong com GUI** — depende de `jogo` (loop fixo, Retangulo, teclado).
3. **Wordle-like com GUI** — depende de `janela` (teclado+texto) e de
   `aleatorio`.

Nenhum dos três é implementável/testável antes de `janela` existir
(11.2) — e “testável” aqui significa rodar abrindo janela de verdade:
este agente roda na sua máquina Windows, então dá para abrir, capturar
evidência (processo/etapa de frames) e fechar via automação, mas
interação visual fina (arrastar com mouse) só com você presente.
Sequência coerente: aprovar este 11.0 → 11.1 matriz → 11.2 janela →
11.3 jogo → projetos finais como demos oficiais de 11.3/11.5.

## 6. Decisões necessárias (D1–D8)

- **D1** nome do módulo denso (`matrizd`/`MatrizDensa` proposto).
- **D2** indexação: métodos (A, recomendado) vs sintaxe nova (B).
- **D3** broadcasting mínimo proposto (idênticas, linha, coluna, escalar).
- **D4** dtype inferido (proposto) vs explícito.
- **D5** álgebra linear: `nalgebra` (crate) vs Gauss-Jordan em Nebula.
- **D6** imagens: crate `image` vs PNG-decodificado-à-mão (só PNG).
- **D7** Linux: aprovar `libX11` como dependência opcional de build+runtime?
- **D8** embarque: stub único (A, recomendado) vs lite/full (B).

## 7. Impacto estimado no binário (ordem de grandeza)

| Item | Stub | Payload de programas |
|---|---|---|
| matriz Nebula | +0 | +tamanho do código importado |
| álgebra `nalgebra` | +300–800 KB | +0 |
| janela (FFI Win32) | +50–150 KB | +0 |
| `image` (PNG+JPEG) | +1–3 MB | +0 |
| som winmm (FFI) | +10 KB | +0 |
