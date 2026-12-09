#!/usr/bin/env python3
"""Gera vscode-nebula/themes/neb.json mesclando as associações do
Material Icon Theme (instalado localmente) com os ícones da Nebula.

Por quê: o loader de temas de ícone do VS Code atual ignora `extends`
(verificado no VS Code 1.149: nenhum acesso a `.extends` no caminho de
carga) — um tema que só define os ícones Nebula apaga os dos outros
arquivos. A integração que funciona em qualquer versão é um tema
autocontido: todas as associações do Material + overrides Nebula, com
os SVGs copiados para vscode-nebula/icons-material/ (Material Icon
Theme é MIT — ver LICENSE-material-icons.txt, copiado junto).

Uso (a partir de rustneb/):  python scripts/gen_icon_theme.py
Requer o Material Icon Theme instalado em ~/.vscode/extensions.
"""
import glob
import json
import os
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXT = ROOT / "vscode-nebula"
DEST_ICONS = EXT / "icons-material"


def find_material():
    pats = sorted(glob.glob(os.path.expanduser(
        r"~\.vscode\extensions\pkief.material-icon-theme-*")))
    if not pats:
        sys.exit("Material Icon Theme não encontrado em ~/.vscode/extensions")
    return Path(pats[-1])


def main():
    mat = find_material()
    src_theme = mat / "dist" / "material-icons.json"
    data = json.loads(src_theme.read_text(encoding="utf-8"))
    icons_src = mat / "icons"

    # --- copia os SVGs referenciados -------------------------------------
    if DEST_ICONS.exists():
        shutil.rmtree(DEST_ICONS)
    DEST_ICONS.mkdir(parents=True)
    defs = data.get("iconDefinitions", {})
    copiados = 0
    for _name, defi in defs.items():
        p = defi.get("iconPath", "")
        base = p.replace("\\", "/").rstrip("/").split("/")[-1]
        src = icons_src / base
        if not src.exists():
            print(f"AVISO: ícone referenciado ausente: {base}", file=sys.stderr)
            continue
        shutil.copy2(src, DEST_ICONS / base)
        copiados += 1
    # licença (atribuição MIT)
    for lic in mat.glob("LICENSE*"):
        shutil.copy2(lic, EXT / "LICENSE-material-icons.txt")
        break

    # --- tema mesclado -----------------------------------------------------
    merged = {}
    for key in ("file", "fileExtensions", "fileNames", "folder", "folderExpanded",
                "folderNames", "folderNamesExpanded", "rootFolder", "rootFolderExpanded",
                "rootFolderNames", "rootFolderNamesExpanded", "languageIds",
                "hidesExplorerArrows"):
        if key in data:
            merged[key] = data[key]

    new_defs = {}
    for name, defi in defs.items():
        p = defi.get("iconPath", "")
        base = p.replace("\\", "/").rstrip("/").split("/")[-1]
        nd = dict(defi)
        nd["iconPath"] = f"../icons-material/{base}"
        new_defs[name] = nd
    # overrides Nebula (paths relativos a themes/neb.json)
    new_defs["nebula-file"] = {"iconPath": "../neb.png"}
    new_defs["nebula-module-file"] = {"iconPath": "../modneb.png"}
    new_defs["nebula-folder"] = {"iconPath": "../nebfolder.svg"}
    new_defs["nebula-folder-open"] = {"iconPath": "../nebfolder.svg"}
    merged["iconDefinitions"] = new_defs

    fe = dict(merged.get("fileExtensions", {}))
    fe["neb"] = "nebula-file"
    fe["modneb"] = "nebula-module-file"
    merged["fileExtensions"] = fe

    lid = dict(merged.get("languageIds", {}))
    lid["nebula"] = "nebula-file"
    merged["languageIds"] = lid

    pastas = ["neb", "nebula", "__nebula__", ".nebula", "src-nebula", "src-neb", "__neb__", ".neb"]
    fn = dict(merged.get("folderNames", {}))
    fne = dict(merged.get("folderNamesExpanded", {}))
    for p in pastas:
        fn[p] = "nebula-folder"
        fne[p] = "nebula-folder-open"
    merged["folderNames"] = fn
    merged["folderNamesExpanded"] = fne

    out = EXT / "themes" / "neb.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(merged, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"tema gerado: {out} ({copiados} SVGs copiados de {mat.name})")


if __name__ == "__main__":
    main()
