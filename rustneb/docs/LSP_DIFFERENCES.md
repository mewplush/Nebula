# Diferenças intencionais pyneb × rustneb (LSP/linter)

Registre aqui cada divergência consciente entre o diagnóstico do
rustneb e o do pyneb, com o motivo. Referência: `docs/LSP_PARITY.md`.

## Stage 9.3 (linter)

- **Vocabulário de tipos:** o rustneb usa `inteiro`, `real`, `texto`
  como nomes de anotação correntes (Stage 6); o pyneb usa `número`,
  `string` e desconhece `inteiro`/`real`/`texto` (NEB301 nesses
  casos). O linter do rustneb aceita os dois vocabulários.
  Consequência: `declarar x: inteiro = "texto"` é NEB302 no rustneb
  e NEB301 no pyneb; idem NEB304/NEB305 com `inteiro`.
- **Tuplas/mesas/uniões:** o pyneb tem `tupla`, `mesa` (set) e uniões
  `tipo ou tipo`; o rustneb não tem tupla/mesa (NEB301), mas uniões e o
  açúcar `tipo?` (= `tipo ou nulo`) foram adicionados em 2026-12-08.
- **NEB306:** o pyneb rejeita com NEB001 a forma
  `função f() -> inteiro` seguida de corpo em bloco na linha seguinte
  em um dos casos testados (parser do pyneb); o rustneb aceita e
  emite NEB306. Diferença de sintaxe, não de regra.
- **NEB001 posição de EOF:** última coluna pode diferir em 1
  (pyneb aponta o fim do último token; rustneb, a posição corrente).
- **Keywords:** o pyneb exige `função` acentuado; o rustneb aceita
  também `funcao` (ambos os motores). Não é diferença de diagnóstico.

## Stage 9.0 (decisões)

- Posições: a AST do rustneb só tem posição de início; ranges são
  derivados (Pos + comprimento do lexema na linha). NEB401/501/502 já
  batiam; demais ajustados em 9.3 via busca do nome na linha.
