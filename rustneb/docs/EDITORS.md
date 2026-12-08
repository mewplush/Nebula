# Editores além do VS Code (Stage 9.8)

Qualquer editor que fale LSP sobre stdio funciona com `neb lsp`.
Configurações mínimas:

## Neovim (nativo, 0.11+)

Em `~/.config/nvim/init.lua`:

```lua
vim.lsp.config.nebula = {
  cmd = { "neb", "lsp" },
  filetypes = { "nebula" },
  root_markers = { ".neblint", ".git" },
}
vim.lsp.enable("nebula")
vim.filetype.add({ extension = { neb = "nebula", modneb = "nebula" } })
```

## Helix (`languages.toml`)

```toml
[[language]]
name = "nebula"
scope = "source.nebula"
file-types = ["neb", "modneb"]

[language-server.nebula]
command = "neb"
args = ["lsp"]
```

## Sublime Text (LSP)

Em `Preferences > Package Settings > LSP > Servers`:

```json
"nebula": {
  "command": ["neb", "lsp"],
  "selector": "source.nebula"
}
```

## Verificação

O teste de transcrição (`stage9_transcript*`) já exercita o servidor
por um cliente stdio genérico (não-VS Code), cobrindo
initialize/didOpen/didChange/diagnostics/shutdown/exit. Os recursos
de 9.5/9.6 usam o mesmo transporte.
