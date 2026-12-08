# Concorrência: opções e trade-offs (Stage 10.0)

Documento de opções — **nenhuma implementação neste estágio**. Serve para as
APIs da stdlib (10.1+) nascerem compatíveis com a escolha futura sem
implementá-la agora.

## 1. Por que isto é um problema hoje (fatos)

- `Value` é inteiramente `Rc`/`RefCell` (`nebrt/src/value.rs`): listas,
  dicts, closures (`captures: Vec<Rc<RefCell<Value>>>`), instâncias.
  `NativeClosure` guarda `*mut TValue` crus e `Rc<RefCell<Globals>>`.
- A ABI do backend nativo guarda erro, posição, arquivo e o gancho
  `HOST_CALL` em **thread-locals** (`nebrt/src/ffi.rs:81`) — semântica
  "um programa por thread" embutida.
- O backend nativo assume frames/registradores do host na mesma thread que
  compilou/executa; o VM do nebforge é single-thread por construção.
- Conclusão: threads reais exigem trocar o modelo de propriedade do
  runtime inteiro, não é uma feature de biblioteca.

## 2. Opções

### A. Tarefas cooperativas numa thread (fibers/coroutines)

Uma fila de tarefas na mesma thread; troca de contexto só em pontos de
cedência explícitos (`esperar`, I/O bloqueante futuro, `ceder()`).
Compatível com `Rc` sem nenhuma mudança de representação.

- Prós: zero troca de `Value`; determinístico (testável); casa com um
  runtime single-thread; `tempo.esperar` vira cedência natural.
- Contras: não usa multicore; tarefa mal-comportada trava tudo;
  I/O real precisa de polling não-bloqueante (trabalho novo no Tier 2).

### B. Threads do SO com `Arc`/`Mutex` em tudo

Trocar `Rc<RefCell<T>>` por `Arc<Mutex<T>>`, `dyn Fn` por `Fn + Send + Sync`,
eliminar `*mut TValue` das closures nativas, estado da ABI por contexto
em vez de thread-local.

- Prós: paralelismo real; APIs familiares (spawn/juntar canal).
- Contras: é a maior refatoração possível no runtime — toca `Value`,
  os três motores, o backend nativo (frames atravessam threads?) e o FFI;
  risco alto de regressão no bootstrap; `RefCell` hoje também protege
  contra reentrância que `Mutex` transformaria em deadlock silencioso.
  Incompatível com entregar a stdlib do Stage 10 no prazo.

### C. Paralelismo por processos (mensagens serializáveis)

Programa principal sobe processos-filho `neb` executando funções Nebula
puras; comunicação por stdin/stdout com formato serializado (Tier 4:
`serializacao`/`json`).

- Prós: isolamento total (sem tocar `Value`); usa multicore; casa com o
  Tier 2 (`processo`) que já precisa de desenho de segurança.
- Contras: só valores serializáveis atravessam (nada de closures/handles);
  custo de processo por tarefa; Windows exige cuidado com criação de
  processos e pipes (sem C compiler, mas com `std::process`).

### D. Fibras empilháveis só no runtime Rust (interp/IR)

Trocar a pilha de chamadas dos motores por pilhas heap separadas por tarefa,
mantendo `Rc` (tudo na mesma thread, mas troca em qualquer chamada).

- Prós: cedência transparente (sem API nova).
- Contras: refatoração profunda dos três motores e do backend nativo
  (que não pode trocar pilha no meio de código gerado); ganho sobre A não
  justifica agora.

## 3. Recomendação

1. **Stage 10 não implementa concorrência.** `tempo.esperar`/`dormir` do
   Tier 2 é bloqueio simples de thread (`std::thread::sleep`), sem API de
   tarefa. Nada de `async`/`await` na linguagem neste estágio.
2. APIs novas nascem **agnósticas**: nenhuma função da stdlib presume
   "ninguém mais toca neste objeto" além do que `RefCell` já garante;
   estado compartilhado vai para objetos explícitos (futuros opacos),
   nunca para globais mutáveis novos.
3. Se um dia houver concorrência, a ordem natural é **A → C**:
   tarefas cooperativas primeiro (baratas, compatíveis), processos depois
   (paralelismo real sem `Arc`). **B só com decisão explícita** de custo,
   provavelmente pós-bootstrap estável e com suíte de regressão grande.
4. **Q8 (para o usuário):** concorrência cooperativa (A) entra como
   objetivo pós-10.4, ou fica fora do horizonte até o redesign de `Value`?

## 4. Impacto nas libs do Stage 10

| Lib | Impacto da decisão |
|---|---|
| `tempo` | `esperar` bloqueante agora; cooperativo depois muda só a implementação |
| `es`/`arquivo` | leitura bloqueante; nada de callbacks de conclusão |
| `processo` | é a porta natural para a opção C — desenhar já pensando em canal serializável |
| `aleatorio` | PRNG por instância (objeto com estado), nunca global mutável compartilhado |
| `colecoes` | estruturas novas não prometem thread-safety; documentar "uso numa thread" |
