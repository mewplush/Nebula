#!/usr/bin/env python3
"""Gera docs/STDLIB.md a partir das doc-comments de stdlib/*.neb.

Uso (a partir de rustneb/):  python scripts/gen_stdlib_docs.py
A fonte é a mesma do hover do LSP: bloco de comentários `#` contíguo
imediatamente acima de cada definição pública. Privados (`_nome`) fora.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STDLIB = ROOT / "stdlib"
OUT = ROOT / "docs" / "STDLIB.md"

TIERS = [
    ("Tier 1 — texto, matemática, coleções e valores",
     ["texto", "matematica", "colecoes", "valores", "erros", "bytes"]),
    ("Tier 2 — entrada/saída, sistema e tempo",
     ["es", "arquivo", "caminho", "diretorio", "sistema", "processo", "tempo", "aleatorio"]),
    ("Tier 3 — utilitários de programa",
     ["log", "cli", "bench", "diff"]),
    ("Tier 4 — formatos e dados",
     ["regex", "url", "hash", "csv", "json", "toml", "compressao", "serializacao"]),
    ("Stage 11 — matriz, janela, jogo e GUI",
     ["matrizd", "janela", "jogo", "gui"]),
]


def read_lines(path: Path):
    data = path.read_bytes()
    lines = []
    for raw in data.split(b"\n"):
        try:
            lines.append(raw.decode("utf-8").rstrip("\r"))
        except UnicodeDecodeError:
            lines.append(raw.decode("latin-1").rstrip("\r"))
    return lines


def split_top_commas(s: str):
    parts, depth, atual = [], 0, ""
    for ch in s:
        if ch in "[(":
            depth += 1
        elif ch in "])":
            depth -= 1
        if ch == "," and depth == 0:
            parts.append(atual)
            atual = ""
        else:
            atual += ch
    if atual.strip():
        parts.append(atual)
    return [p.strip() for p in parts]


def clean_params(raw: str) -> str:
    parts = split_top_commas(raw)
    if parts:
        first = parts[0]
        m = re.match(r"esse\b", first)
        if m:
            parts = parts[1:]
    return ", ".join(parts)


def parse_signature(text: str):
    """Devolve (nome, params_limpos, retorno, estatico) ou None."""
    estatico = bool(re.match(r"(estatico|estático)\b", text))
    m = re.match(r"(?:estatico|estático)?\s*(funcao|função|construtor|principal)\b", text)
    if not m:
        return None
    resto = text[m.end():].strip()
    kw = m.group(1)
    nome = kw
    if kw in ("funcao", "função"):
        mn = re.match(r"(\w+)", resto)
        if not mn:
            return None
        nome = mn.group(1)
        resto = resto[mn.end():].strip()
        if resto.startswith("usando"):
            resto = resto[len("usando"):].strip()
    if not resto.startswith("("):
        return None
    depth = 0
    fim = None
    for i, ch in enumerate(resto):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
            if depth == 0:
                fim = i
                break
    if fim is None:
        return None
    params_raw = resto[1:fim]
    ret = resto[fim + 1:].strip()
    params = clean_params(params_raw)
    eh_ctor = kw in ("construtor", "principal")
    is_static = estatico or (not eh_ctor and not re.match(r"esse\b", split_top_commas(params_raw)[0]) if split_top_commas(params_raw) else False)
    return nome, params, ret, is_static


def collect(path: Path):
    lines = read_lines(path)
    # blocos de comentário contíguos (para o cabeçalho do módulo)
    blocks = []
    cur = []
    for ln in lines:
        if ln.lstrip().startswith("#"):
            cur.append(ln.lstrip().lstrip("#").strip())
        else:
            if cur:
                blocks.append(cur)
                cur = []
    if cur:
        blocks.append(cur)
    header = ""
    for b in blocks:
        joined = " ".join(b)
        if "neblib" in joined:
            header = joined
            break

    classes = []          # dicts: nome, pai, doc, metodos[(sig,doc)], campos[], constantes[]
    consts_mod = []
    funcs_mod = []        # (sig, doc) de topo
    classe_atual = None
    enum_atual = None
    pending_doc = []
    i = 0
    while i < len(lines):
        ln = lines[i]
        stripped = ln.strip()
        indent = len(ln) - len(ln.lstrip())
        if stripped.startswith("#"):
            pending_doc.append(stripped.lstrip("#").strip())
            i += 1
            continue
        if stripped == "":
            pending_doc = []
            i += 1
            continue
        doc = " ".join(pending_doc).strip()
        pending_doc = []

        m_classe = re.match(r"classe\s+(\w+)(?:\s+extende\s+(\w+))?", stripped)
        m_enum = re.match(r"enum\s+(\w+)", stripped)
        if indent == 0 and m_classe:
            nome = m_classe.group(1)
            classe_atual = {
                "nome": nome, "pai": m_classe.group(2), "doc": doc,
                "metodos": [], "campos": [], "constantes": [], "privada": nome.startswith("_"),
            }
            classes.append(classe_atual)
            enum_atual = None
            i += 1
            continue
        if indent == 0 and m_enum:
            enum_atual = {"nome": m_enum.group(1), "doc": doc, "variantes": [], "privada": m_enum.group(1).startswith("_")}
            classes.append(enum_atual)
            classe_atual = None
            i += 1
            continue
        if indent == 0 and stripped == "fim":
            classe_atual = None
            enum_atual = None
            i += 1
            continue

        # junta continuação até fechar parênteses (assinaturas longas)
        text = stripped
        if text.split("=>")[0].count("(") > text.split("=>")[0].count(")"):
            j = i + 1
            while j < len(lines) and text.count("(") > text.count(")"):
                text += " " + lines[j].strip()
                j += 1
            i = j - 1
        head = text.split("=>")[0].strip()

        if enum_atual is not None and indent == 2 and re.fullmatch(r"[A-Za-z_]\w*", stripped):
            enum_atual["variantes"].append(stripped)
            i += 1
            continue

        m_const = re.match(r"(?:declarar\s+)?constante\s+(\w+)", stripped)
        if m_const:
            cnome = m_const.group(1)
            if not cnome.startswith("_"):
                if classe_atual is not None and indent == 2:
                    classe_atual["constantes"].append(cnome)
                elif indent == 0:
                    consts_mod.append(cnome)
            i += 1
            continue

        if classe_atual is not None and not classe_atual.get("privada"):
            m_decl = re.match(r"declarar\s+(\w+)", stripped)
            if m_decl and indent == 2 and not m_decl.group(1).startswith("_"):
                classe_atual["campos"].append(m_decl.group(1))
                i += 1
                continue
            sig = parse_signature(head)
            if sig:
                nome, params, ret, estatico = sig
                if not nome.startswith("_"):
                    prefixo = "estático " if estatico else ""
                    assinatura = f"{prefixo}{nome}({params})" + (f" {ret}" if ret.startswith("->") and ret[2:].strip() else "")
                    classe_atual["metodos"].append((assinatura, doc))
                i += 1
                continue
        elif classe_atual is None and indent == 0:
            sig = parse_signature(head)
            if sig:
                nome, params, ret, estatico = sig
                if not nome.startswith("_"):
                    assinatura = f"{nome}({params})" + (f" {ret}" if ret.startswith("->") and ret[2:].strip() else "")
                    funcs_mod.append((assinatura, doc))
                i += 1
                continue
        i += 1
    return header, classes, consts_mod, funcs_mod


def main():
    out = []
    out.append("# Biblioteca padrão da Nebula (`stdlib/`)")
    out.append("")
    out.append("A API pública da linguagem mora aqui: **classes utilitárias**")
    out.append("(`Texto`, `Matematica`, `Arquivos`, `Janela`...) sobre um núcleo")
    out.append("mínimo de funções nativas. Para código novo, prefira estas")
    out.append("classes; os builtins globais estão em [BUILTINS.md](BUILTINS.md)")
    out.append("e são o núcleo/compatibilidade (ver [DESIGN.md](DESIGN.md) §1).")
    out.append("")
    out.append("Este arquivo é **gerado** das doc-comments de `stdlib/*.neb`")
    out.append("(a mesma fonte do hover do LSP) — para regenerar após editar")
    out.append("a stdlib: `python scripts/gen_stdlib_docs.py` (a partir de")
    out.append("`rustneb/`). Convenções de escrita: [DESIGN.md](DESIGN.md);")
    out.append("tutorial: [TUTORIAL.md](TUTORIAL.md).")
    out.append("")
    total_classes = 0
    total_metodos = 0
    for titulo, mods in TIERS:
        out.append(f"## {titulo}")
        out.append("")
        for mod in mods:
            path = STDLIB / f"{mod}.neb"
            if not path.exists():
                print(f"AVISO: módulo ausente: {mod}", file=sys.stderr)
                continue
            header, classes, consts_mod, funcs_mod = collect(path)
            out.append(f"### `{mod}` (`stdlib/{mod}.neb`)")
            out.append("")
            if header:
                out.append(header)
                out.append("")
            if consts_mod:
                out.append("Constantes do módulo: " + ", ".join(f"`{c}`" for c in consts_mod) + ".")
                out.append("")
            for cls in classes:
                if cls.get("privada"):
                    continue
                total_classes += 1
                nome = cls["nome"]
                if "variantes" in cls:
                    out.append(f"#### enum `{nome}`")
                    out.append("")
                    if cls["doc"]:
                        out.append(cls["doc"])
                        out.append("")
                    out.append("Valores: " + ", ".join(f"`{v}`" for v in cls["variantes"]) + ".")
                    out.append("")
                    continue
                pai = f" extende `{cls['pai']}`" if cls.get("pai") else ""
                out.append(f"#### classe `{nome}`{pai}")
                out.append("")
                if cls["doc"]:
                    out.append(cls["doc"])
                    out.append("")
                if cls["constantes"]:
                    out.append("Constantes: " + ", ".join(f"`{c}`" for c in cls["constantes"]) + ".")
                    out.append("")
                if cls["campos"]:
                    out.append("Campos: " + ", ".join(f"`{c}`" for c in cls["campos"]) + ".")
                    out.append("")
                for assinatura, mdoc in cls["metodos"]:
                    total_metodos += 1
                    linha = f"- `{assinatura}`"
                    if mdoc:
                        linha += f" — {mdoc}"
                    out.append(linha)
                if cls["metodos"]:
                    out.append("")
            for assinatura, fdoc in funcs_mod:
                linha = f"- `{assinatura}`"
                if fdoc:
                    linha += f" — {fdoc}"
                out.append(linha)
            if funcs_mod:
                out.append("")
    OUT.write_text("\n".join(out) + "\n", encoding="utf-8")
    print(f"STDLIB.md: {total_classes} classes/enums, {total_metodos} métodos/funções")


if __name__ == "__main__":
    main()
