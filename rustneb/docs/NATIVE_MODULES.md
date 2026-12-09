# Desenho da interface de módulos nativos (Stage 10.0)

Desenho da fronteira nativo×Nebula, implementado no Stage 10/11
(specs, erros tipados, objetos opacos) e ainda vigente para os itens
adiados (`Bytes`/`Processo` como opacos). Violações ao desenho exigem
atualizar este arquivo no mesmo commit. Convenções de escrita:
`DESIGN.md`.

## 1. Estado atual (fatos)

- Registro: `install_builtins_into` / `install_stdlib_into`
  (`nebrt/src/builtins.rs:42,113`) gravam `Value::Native(Rc<dyn Fn(Vec<Value>)
  -> Result<Value, String>>)` (`nebrt/src/value.rs:17`) no ambiente global.
  Sem metadados: nome/assinatura/doc não acompanham a função — o LSP mantém
  três listas manuais divergentes (`resolver.rs::BUILTIN_NAMES`,
  `nebanalysis/src/lint.rs::BUILTINS`,
  `nebanalysis/src/server.rs::BUILTIN_NAMES_LSP`).
- Despacho: os três motores chamam `Value::Native` direto e convertem o
  `String` de erro em `NebError::runtime` (nome fixo
  `"Erro em Tempo de Execução"`) na posição da chamada.
  Backend nativo (`src/native.rs`) despacha via `Value::Native` como
  fallback e rejeita `Func`/`IRClosure`.
- ABI do backend nativo: `RuntimeTable` v3 (`nebrt/src/ffi.rs:626`), ordem
  fixa de campos, `TValue` de 16 bytes (tags 0–11; heap ⇒ `Box<Value>`),
  erros/posição em thread-locals, `rt_call` delega não-nativas ao gancho
  `HOST_CALL` (thread-local) do host. Código Cranelift gerado endereça a
  tabela por `offset_of!` na mesma build.
- `Value` usa `Rc`/`RefCell` em toda parte (listas, dicts, closures,
  instâncias, `NativeClosure.captures` como `*mut TValue`): **nada é
  `Send`/`Sync`**. Funções `Native` não podem capturar estado que atravesse
  threads (concorrência é trabalho adiado — ver `stdlib/STATUS.md`).
- Não existe objeto opaco nativo: `member_get_value`, `binop_values`,
  indexação e `IterInit` só conhecem os tipos da linguagem; instâncias não
  têm sobrecarga de operadores em nenhum motor.
- nebforge: a VM em Nebula (`nebforge/vm.neb:1-6`) delega binops/membros/
  chamadas ao runtime S0 sobre valores hospedeiros; closures/classe/módulo
  dela são dicts com etiqueta. Programas compilados por ele (payload v2)
  executam no stub S0.

## 2. Registro de módulos nativos

Novo módulo `nebrt::native` (arquivo `nebrt/src/native.rs`) com:

```rust
pub struct NativeSpec {
    pub name: &'static str,            // nome público PT
    pub module: &'static str,          // ex.: "matematica", "" p/ globais
    pub min_args: usize, pub max_args: usize, // max = usize::MAX p/ variádico
    pub params: &'static [&'static str],       // nomes p/ assinatura/doc
    pub ret: &'static str,              // texto do tipo de retorno
    pub doc: &'static str,              // markdown PT (hover)
    pub since: &'static str,            // versão neblib
}
pub struct NativeFn { pub spec: &'static NativeSpec,
                      pub f: Rc<dyn Fn(Vec<Value>) -> Result<Value, NativeError>> }
```

- `Value::Native(Rc<NativeFn>)` substitui `Value::Native(Rc<dyn Fn...>)`.
  Call sites afetados são poucos e mecânicos (os três motores + `ffi.rs` +
  `ops.rs` membros que fabricam `Value::Native`).
- Registro único: `pub fn native_registry() -> Vec<&'static NativeFn>`
  montado por `install_*_into`. Os três motores instalam **ao mesmo tempo**
  as funções e os metadados; o LSP consome o mesmo registro (nebanalysis já
  depende de nebrt) — fim das três listas manuais (§6).
- Funções variádicas (`falar`, `formatar`) declaram `max_args = usize::MAX`
  e fazem a própria validação de conteúdo; aridade mínima é checada pelo
  invólucro `NativeFn::call`, produzindo a mensagem padrão de `DESIGN.md` §6.

**Q5 (decisão antes de 10.1):** trocar o payload de `Value::Native` (acima)
ou manter `Rc<dyn Fn>` e guardar specs num mapa `nome -> spec` paralelo no
`Env`? Recomendação: trocar o payload — mapa paralelo quebra quando função
nativa é passada como valor (callback), e o payload carrega o spec junto.

## 3. Conversão de argumentos e erros

```rust
pub enum NativeError {
    Msg(String),                              // compat: vira "Erro em Tempo de Execução"
    Typed { name: &'static str, details: String }, // novo: nomeia o tipo p/ `capturar`
}
```

- `Typed.name` preenche `NebError.name`; `error_to_value`
  (`nebrt/src/ops.rs:330`) já expõe `e.name` como `tipo` — zero mudança no
  dict. Nomes iniciais conforme `DESIGN.md` §6 (`Erro de Arquivo` etc.).
- Helpers de extração padronizados (substituem os `a_str`/`a_int` locais com
  mensagens inconsistentes): `arg_str(args,i)`, `arg_int`, `arg_float`,
  `arg_list`, `arg_dict`, `arg_func`, `arg_bool`, todos com mensagem
  `"esperava <tipo> no argumento <i+1>"` e checagem de i64 (overflow ⇒ erro
  de estouro existente, nunca wrap silencioso). Conversão float→int **não**
  é implícita nos helpers novos (hoje `a_int` trunca — manter só onde a API
  histórica já trunca, documentado).
- Erro de SO/IO (fs, relógio) vira `Typed` com a mensagem do sistema após o
  `:` ("não consegui ler 'x': ..."), padrão já usado em `ler_arquivo`.

## 4. Objetos opacos nativos

Pré-requisito de `bytes` (buffer), `colecoes` (deque/pilha/fila) e Tier 2
(handles de arquivo/processo). Proposta:

```rust
pub struct NativeTypeSpec {
    pub type_name: &'static str,        // nome PT p/ tipo()/hover ("bytes")
    pub members: &'static [(&'static str, MemberSpec)],
    pub binop: Option<fn(&Value,&Value,BinOp,&dyn Fn...) -> ...>, // ver abaixo
    ...
}
pub struct NativeObject {
    pub spec: &'static NativeTypeSpec,
    pub inner: Rc<RefCell<dyn Any>>,    // estado opaco, thread-local como o resto
}
Value::NativeObject(Rc<NativeObject>)   // novo tag 12 na ABI
```

Pontos de despacho a estender (todos hoje só conhecem tipos da linguagem):
`member_get_value`/`member_set`, `binop_values` (operadores e comparações),
`index_get`/`index_set`, iteração (`IterInit`/`IterNext` da IR + host do
backend nativo), `eq_val`, `val_to_string`, `type_name_pt`, truthiness e
`len` (`tamanho`).

- Métodos: `MemberSpec { name, spec: NativeSpec, f: fn(&NativeObject, Vec<Value>) }`
  — acesso vira `Value::Native` **ligado** ao objeto (mesmo truque do
  `bind` de métodos de classe), então os motores não mudam para métodos.
- Operadores: tabela `binop: Option<fn(&NativeObject, &Value, BinOp) -> Result<Value, NativeError>>`
  + espelho para o operando da direita ser o objeto. Comparação (`<` etc.)
  usa o mesmo gancho; `==` sem gancho definido ⇒ identidade (`Rc::ptr_eq`),
  nunca igualdade estrutural silenciosa.
- Iteração: gancho `iter_next(&NativeObject) -> Option<Value>` com estado
  dentro do objeto; `para cada` sobre objeto sem gancho ⇒ erro
  `"Valor não é iterável no 'para cada'"` (mensagem existente).
- nebforge: valores hospedeiros opacos atravessam a VM dele sem que ela
  precise entendê-los (ela já delega binop/member ao S0) — **ponto a
  verificar** no 10.1: todo caminho da `vm.neb` que faz `tipo(v)` sobre
  valor deve ter passthrough para tag desconhecida. Programas compilados
  pelo nebforge rodam no stub S0, então o tag 12 só precisa existir no S0.
- ABI: tag nova `12 = nativo-opaco` (heap `Box<Value>`, ownership já
  documentada em `ffi.rs`). `RuntimeTable` **v4 com campos novos só no fim**
  (ordem antiga intocada); o backend nativo só usa v4 quando o programa
  toca objeto opaco, mantendo programas v3 executáveis.

**Q6:** objetos opacos devem ser copiáveis entre motores por valor (cópia
profunda) ou são identidade única? Recomendação: identidade única
(`Rc`), como lista/dict hoje.

## 5. Módulos nativos × `importar`

Módulo nativo registra funções/objetos num namespace igual ao de módulo
Nebula: `importar nome de matematica` e `importar matematica como m` devem
funcionar sem o usuário saber se é nativo ou `.neb`. Implementação:
`locate_module` ganha um passo 0 — consulta o registro nativo antes do
disco; o `bundle` de bytecode embute o **nome** do módulo nativo e o loader
instala do registro (nunca serializar `Rc<dyn Fn>`).

Ordem de busca (mudança apenas aditiva): registro nativo → arquivo atual →
`.` → `$NEB_STDLIB` → `<dir do neb>/stdlib`, preservando a ordem atual
relativa dos caminhos em disco (`interpreter.rs:541`).

Colisão nome nativo × arquivo local do usuário: arquivo local vence
(passo 0 é só para nomes que o registro declara como stdlib) — **Q7:**
confirmar essa precedência ou preferir nativo sempre.

## 6. LSP a partir do registro único

- `nebanalysis` passa a receber `native_registry()` (funções + specs de
  membros por tipo) e gerar completion/hover/signature-help daí.
  `BUILTIN_NAMES*` manuais são removidos dos três lugares; teste de deriva
  novo: todo nome em `install_builtins_into` ∈ registro e vice-versa.
- Hover de função nativa mostra `spec.doc`; completion usa `spec.params`
  para o detalhe. Membros de `lista`/`texto`/`dicionário` hoje fabricados
  em `ops.rs` ganham spec no mesmo registro (fonte única também para os
  métodos, não só globais).

## 7. Restrições que valem para qualquer módulo novo

1. Sem dependência C/link/external tool; crate nova só pura-Rust, justificada
   em uma linha no PR, Windows + Linux/macOS (ver `DESIGN.md` §8).
2. Nenhum estado global mutável fora de thread-locals já existentes;
   caches devem ser por `Env`/módulo (testes rodam motores em paralelo).
3. Toda função pública tem spec completa antes do merge (sem spec = sem
   completion/hover = fora do padrão do Stage 10).
4. Testes nos três motores + bootstrap quando tocar `nebrt`/`Value`/ABI.
