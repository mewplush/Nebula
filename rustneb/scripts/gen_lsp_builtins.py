"""Gera nebforge/lsp_builtins.neb a partir de docs/BUILTINS.md (gerado de
native_specs()) + a ordem de BUILTIN_NAMES_LSP em nebanalysis/server.rs.
Rode: python scripts/gen_lsp_builtins.py"""
import pathlib, re

ROOT = pathlib.Path(__file__).resolve().parent.parent
md = (ROOT / 'docs' / 'BUILTINS.md').read_text(encoding='utf-8')
srv = (ROOT / 'nebanalysis' / 'src' / 'server.rs').read_text(encoding='utf-8')

specs = {}
for m in re.finditer(r'\|\s*`([^`]+)`\s*\|\s*([^|]+?)\s*\|', md):
    sig = m.group(1).strip()
    desc = m.group(2).strip()
    nome = sig.split('(')[0].strip().lstrip('`')
    if nome and nome not in specs:
        specs[nome] = (sig, desc)

bloco = re.search(r'BUILTIN_NAMES_LSP[^=]*=\s*&?\[(.*?)\];', srv, re.S).group(1)
nomes = re.findall(r'"([^"]+)"', bloco)


def esc(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n') + '"'


linhas = [
    '# Tabela de builtins do LSP em Nebula — GERADA por scripts/gen_lsp_builtins.py.',
    '# Nao editar a mao: mude a spec em nebrt e regenere (BUILTINS.md vem da mesma fonte).',
    '',
    'declarar BUILTINS_LSP = {',
]
for nome in dict.fromkeys(nomes):
    if nome in specs:
        sig, desc = specs[nome]
        linhas.append(f'  {esc(nome)}: {{sig: {esc(sig)}, doc: {esc(desc)}}},')
linhas.append('}')
linhas.append('')
linhas.append('declarar NOMES_BUILTIN_LSP = [' + ', '.join(esc(n) for n in nomes) + ']')
linhas.append('')
out = ROOT / 'nebforge' / 'lsp_builtins.neb'
out.write_text('\n'.join(linhas), encoding='utf-8')
print(f'ok: {out} ({len(specs)} specs no md, {len(nomes)} nomes na lista, '
      f'{sum(1 for n in dict.fromkeys(nomes) if n in specs)} com doc)')
