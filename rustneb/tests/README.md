# Nebula Language Test Suite (Stage 0 baseline)

Each test is a pair of files:

- `test_<name>.neb` — Nebula source program
- `test_<name>.out` — expected output: stdout when the program exits 0,
  stderr when it exits non-zero. Paths in messages are normalized to
  `tests/<file>.neb`.

Run everything with `cargo test` (the integration test in
`integration.rs` runs every `test_*.neb` through the `neb` binary).

Helper modules (not tests — no `test_` prefix): `modmatematica.neb`,
`modcirca.neb`, `modcirb.neb`.

Stage 2 additions: `test_duplicate_declaration`,
`test_undefined_dead_code` (resolver errors at compile time).
The whole suite is also run through the IR backend (`neb run --ir`)
in `ir_run_all_tests` and must produce identical output.

Stage 3: `neb run` now defaults to the bytecode VM (reference via
`--interp`); `vm_run_all_tests` runs the suite through it.
`neb build` embeds bytecode (payload v2, versioned + checksummed,
no source). See `../bench.py`.

Stage 4: runtime moved to the `nebrt` crate (values, ops, builtins,
C-ABI table in `nebrt/src/ffi.rs`). `test_list_equality` (deep list
equality, identity for objects) and `test_import_in_function`
(whole-module import inside a function stays local) added.

Stage 5: native backend (Cranelift, no linker). `neb run` defaults to
native; `--backend vm` keeps the bytecode VM. `native_run_all_tests`
runs the whole suite through the native backend. `neb build` writes a
v3 payload (native section + embedded bytecode fallback, checksummed,
no source). See `../bench.py`.

Stage 6: performance — `inteiro` annotations are boundary-checked in
all engines (`test_annotation_check`) and seed native known-int
inference; VM/IR int fast paths, direct slot access, cell reuse for
non-captured DeclLocal, and member caches in IR/VM and native.
Benchmarks in `../benches/` (locals, classes added).

Stage 7: diagnostics — errors show the source line with a caret
underline (when the source is available; built exes embed no source,
so they show the classic two-line form), undefined-name suggestions
(Levenshtein), and missing-`fim` messages naming the unclosed block.
`neb check` additionally warns about unused names, unreachable code
and literal-vs-annotation type mismatches (`check_*.neb` goldens).
`neb fmt` formats programs idempotently (`fmt_*.neb` goldens);
`neb test [dir]` runs a project's `test_*.neb`/`*_test.neb` files
against their `.out` expectations.

## Current behavior recorded as spec (84 programs)

Stage 1 additions: `test_dict_hash_keys`, `test_dict_unhashable_key`,
`test_dict_delete`, `test_dict_reassign_order`, `test_stdlib_files`,
`test_stdlib_strings`, `test_stdlib_numbers`, `test_stdlib_lists`,
`test_stdlib_dict_globals`, `test_import_namespace`,
`test_import_private_access`, `test_import_private_excluded`,
`test_type_annotations` (annotations parsed and stored, ignored at
runtime), `test_default_per_call`, `test_builtin_env`,
`test_process_exit_zero`. Process-level behavior (`sair` code,
`argumentos`, env vars, `$NEB_STDLIB` search) is covered by extra tests
in `integration.rs` using `prog_argumentos.neb`/`prog_sair.neb`.

- Arithmetic: `test_arithmetic`, `test_arithmetic_overflow`,
  `test_float_division`, `test_float_modulo`, `test_comparison`,
  `test_logical`, `test_and_or_values`, `test_in_operator`,
  `test_compound_assign`
- Strings: `test_string_basic`, `test_string_single_quotes`,
  `test_string_interpolation`, `test_string_methods`,
  `test_string_index`, `test_string_comparison`
- Lists: `test_list_literal`, `test_list_methods`, `test_list_iteration`
- Dicts: `test_dict_literal`, `test_dict_methods`, `test_dict_iteration`,
  `test_dict_assign_index`, `test_dict_duplicate_key`,
  `test_dict_missing_key`
- Control flow: `test_if`, `test_while`, `test_for_each` (in
  `test_list_iteration`/`test_dict_iteration`), `test_for_range`,
  `test_switch`
- Functions: `test_function_basic`, `test_function_defaults`,
  `test_function_types_ignored` (annotations parsed, ignored at runtime),
  `test_lambda_expr`, `test_lambda_block`, `test_lambda_funcao_block`,
  `test_closure_capture`, `test_closure_in_loop`, `test_recursion`,
  `test_recursion_limit`, `test_wrong_arg_count`
- Classes: `test_class_basic`, `test_class_field_defaults`,
  `test_class_inheritance` (`extende`, `super.metodo()`, `super.construtor()`)
- Errors: `test_try_catch`, `test_raise_single`, `test_conferir`,
  `test_undefined_name`, `test_type_error`, `test_division_by_zero`,
  `test_index_out_of_bounds`, `test_const_reassign`,
  `test_break_outside_loop`, `test_super_outside_class`,
  `test_syntax_missing_fim`
- Imports: `test_import_basic`, `test_import_selective`,
  `test_import_no_toplevel_exec`, `test_import_circular`
- Builtins: `test_builtin_tipo`, `test_builtin_tamanho`,
  `test_builtin_conversions`, `test_builtin_faixa`
  (`entrada` is not covered by the harness — it needs stdin)
- Entrypoint: `test_principal_entrypoint`

## Stdlib additions (Stage 8.1)

- `ler_bytes(caminho) -> lista[inteiro]`: lê o arquivo como bytes
  (inteiros de 0 a 255). Erro se não conseguir ler.
- `escrever_bytes(caminho, lista)`: grava os inteiros (0–255) como bytes;
  erro `escrever_bytes() espera inteiros de 0 a 255` para outros valores.
- `escrever_erro(valor)`: escreve o valor convertido em texto na saída de
  erro (stderr), **sem** quebra de linha; retorna `nulo`.

## Bugs found while writing Stage 0 (all fixed before Stage 3)

1. ~~String comparisons ignore the operator~~ — fixed (`cmp_bin` takes a
   string closure per operator). `test_string_comparison` updated.
2. ~~Float modulo unsupported~~ — fixed (float `%`, divisor-zero errors
   like float division). `test_float_modulo` updated.
3. ~~Block lambda via `função` expression doesn't parse~~ — fixed
   (`funcao(x) => { ... }` now parses a block). `test_lambda_funcao_block`
   updated.
4. ~~`quebrar` outside a loop loses the position~~ — fixed
   (`FlowError::Break/Continue` carry the statement `Pos`; IR `FlowErr`
   instrs keep it too). `test_break_outside_loop` updated,
   `test_continue_outside_loop` added.
5. ~~Duplicate dict keys kept twice~~ — **resolved in Stage 1**: the
   ordered hash map updates in place (`{a: 1, a: 2}` is `{a: 2}`),
   pinned by `test_dict_duplicate_key` (golden updated).
6. Fixed before this baseline was recorded (disclosed, not part of Stage 0):
   the parser couldn't parse `^` at all (`mul_expr` had no `Caret` handling);
   a `pow_expr` level was added so `BinOp::Pow` is reachable.

## Semantics decisions (approved before Stage 1)

All items below were decided ("go with your proposals") and implemented
in Stage 1 where applicable: overflow stays an error; int/int stays
float (printing of `5.0` as `5` unchanged); closure capture stays
per-iteration; dict reassignment updates in place keeping position;
string indexing stays by char; `e`/`ou` keep returning operand values;
**default parameters are now evaluated per call** in the defining env;
**`capturar` now binds a dict** `{mensagem, tipo, arquivo, linha, coluna}`
(`test_try_catch`/`test_conferir`/`test_raise_single` goldens updated).
The original notes are kept below for reference.

1. **Integer overflow** → runtime error `Estouro de inteiro` (checked ops).
   Proposal: keep as error in all backends.
2. **Int/int division** → float (`7 / 2` = `3.5`), and a float with no
   fractional part prints without `.0` (`10 / 2` prints `5`, because Rust's
   `f64` Display drops it). Proposal: keep float result; decide separately
   whether `5.0` should print as `5.0` (that would change stdout of
   `test_arithmetic` and must be identical in every backend).
3. **Closure capture in loops** → per-iteration (`test_closure_in_loop`
   prints 1, 2, 3). Proposal: keep per-iteration capture.
4. **Dict ordering** → insertion order; duplicate key keeps both entries
   (item 5 above). Proposal for Stage 1's ordered map: reassigning a key
   updates in place and keeps original position (like Python).
5. **String indexing** → by Unicode char, negative counts from the end.
   Proposal: keep.
6. **`e`/`ou` return operand values**, not just booleans (`0 ou "x"` = `"x"`).
   Proposal: keep (Python-like).
7. **Default parameter values are evaluated once, at definition time**
   (`make_func` evaluates them in the defining env). A mutable default
   would be shared between calls. Proposal: evaluate at call time in the
   closure env (Python keeps def-time; JS differs). Needs your say.
8. **`capturar erro` binds a plain string** containing the formatted error
   (name, details, file, line, column). Stage 1 plans a richer value;
   changing its type will change `test_try_catch`/`test_conferir` output.

## Known limitations (not covered / not yet supported)

- `entrada` (stdin) — untested by the harness.
- Stdlib directory next to the executable (`<dir do neb>/stdlib`) —
  implemented as a search path but only `$NEB_STDLIB` is exercised by tests.
- Single-quoted strings — rejected by the lexer; PyNeb rejects them too,
  so this matches the reference (`test_string_single_quotes` pins it).
- REPL, classes with `privada`, formatted errors with source snippets —
  later stages.
