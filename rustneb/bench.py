#!/usr/bin/env python3
"""Benchmark: nativo (padrão, Stage 5) vs VM (--backend vm).

Roda cada programa em benches/ nos dois modos, mede o tempo e confere que a
saída é idêntica. Uso: python bench.py [caminho-do-neb]
"""
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
NEB = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "debug" / "neb.exe"
PROGRAMS = ["fib.neb", "loops.neb", "strings.neb", "dicts.neb", "locals.neb", "classes.neb", "bytescan.neb"]


def ensure_big_file():
    """Gera benches/_big.neb (~430 KB) se não existir (usado por bytescan.neb)."""
    big = ROOT / "benches" / "_big.neb"
    if big.exists():
        return
    base = (
        "declarar x1 = 1 + 2 * 3\n"
        "funcao f1(a, b)\n"
        "  retornar a * b + x1\n"
        "fim\n"
        "se x1 > 0 entao\n"
        "  falar(f1(2, 3))\n"
        "senao\n"
        "  falar(0)\n"
        "fim\n"
    )
    parts = [base.replace("x1", f"x{i}").replace("f1", f"f{i}") for i in range(3000)]
    big.write_text("".join(parts), encoding="utf-8")


def run(args, reps=3):
    best = None
    out = None
    code = None
    for _ in range(reps):
        start = time.perf_counter()
        r = subprocess.run(args, capture_output=True, text=True, timeout=600)
        elapsed = time.perf_counter() - start
        if best is None or elapsed < best:
            best = elapsed
        out, code = r.stdout, r.returncode
    return best, out, code


def main():
    ensure_big_file()
    print(f"binário: {NEB}\n")
    print(f"{'programa':<14} {'VM (s)':>10} {'nativo (s)':>11} {'speedup':>8}  saída")
    for name in PROGRAMS:
        prog = ROOT / "benches" / name
        t_vm, out_vm, _ = run([str(NEB), "run", "--backend", "vm", str(prog)])
        t_nat, out_nat, _ = run([str(NEB), "run", str(prog)])
        assert out_vm == out_nat, f"saídas divergem em {name}: {out_vm!r} vs {out_nat!r}"
        speedup = t_vm / t_nat if t_nat > 0 else float("inf")
        print(f"{name:<14} {t_vm:>10.3f} {t_nat:>11.3f} {speedup:>7.2f}x  {out_nat.strip()}")


if __name__ == "__main__":
    main()
