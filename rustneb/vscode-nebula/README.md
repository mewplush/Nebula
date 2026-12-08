# Nebula para VS Code

Suporte à linguagem Nebula (`.neb` / `.modneb`): realce de sintaxe,
diagnósticos do linter (NEB*), IntelliSense (completar, hover, ir
para a definição), ações rápidas, renomear, formatação e tokens
semânticos — tudo via o servidor `neb lsp` (rustneb), sem Python nem
Node em tempo de execução (o cliente é fino; o servidor é o binário
`neb`).

## Requisitos

- Binário `neb` no PATH (rustneb, `cargo build --release` e copie
  `neb.exe` para uma pasta no PATH), **ou** ajuste
  `nebula.serverCommand` para o caminho completo.

## Instalação

```powershell
code --install-extension nebula-language-1.0.0.vsix
```

Ou empacote você mesmo:

```powershell
cd vscode-nebula
npm install
npx vsce package
```

## Configuração

| Config | Padrão | Descrição |
|---|---|---|
| `nebula.serverCommand` | `neb` | Binário do servidor (`neb lsp`). O valor legado `nebula` (pyneb) é migrado para `neb`. |
| `nebula.serverArgs` | `["lsp"]` | Argumentos do servidor. |

## Comandos

- **Nebula: Executar arquivo** — roda o `.neb` atual num terminal.
- **Nebula: Gerar executável** — `neb build` gerando `.exe` ao lado.
- **Nebula: Reiniciar servidor** — para e inicia o LSP de novo.
- **Nebula: Mostrar log do servidor** — abre o canal de saída (stderr do servidor).

## Problemas comuns

- **"Não consegui iniciar o servidor"**: o `neb` não está no PATH.
  Confira com `where neb` no terminal e ajuste
  `nebula.serverCommand` para o caminho completo se necessário.
- **Sem diagnósticos**: abra o log do servidor (comando acima) —
  erros de análise aparecem lá, nunca no canal do protocolo.

## Checklist manual (sem VS Code automatizado)

1. Abrir um `.neb` → realce de sintaxe + sublinhados (diagnósticos).
2. Passar o mouse sobre uma função → hover com assinatura.
3. F12 sobre um nome → vai à definição (inclusive em outro módulo).
4. Digitar `p.` após uma instância → completar membros.
5. Ctrl+. sobre um erro de nome → ação rápida "Trocar por …".
6. F2 → renomear símbolo (com prévia).
7. Shift+Alt+F → formatar documento.
8. Comando "Nebula: Reiniciar servidor" → servidor volta sem erros no log.
