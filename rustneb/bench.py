#!/usr/bin/env python3
"""Benchmark: interpretador de referência (--interp) vs VM (padrão).

Roda cada programa em benches/ nos dois modos, mede o tempo e confere que a
saída é idêntica. Uso: python bench.py [caminho-do-neb]
"""
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
NEB = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "debug" / "neb.exe"
PROGRAMS = ["fib.neb", "loops.neb", "strings.neb", "dicts.neb"]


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
    print(f"binário: {NEB}\n")
    print(f"{'programa':<14} {'--interp (s)':>13} {'VM (s)':>10} {'speedup':>8}  saída")
    for name in PROGRAMS:
        prog = ROOT / "benches" / name
        t_ref, out_ref, _ = run([str(NEB), "run", "--interp", str(prog)])
        t_vm, out_vm, _ = run([str(NEB), "run", str(prog)])
        assert out_ref == out_vm, f"saídas divergem em {name}: {out_ref!r} vs {out_vm!r}"
        speedup = t_ref / t_vm if t_vm > 0 else float("inf")
        print(f"{name:<14} {t_ref:>13.3f} {t_vm:>10.3f} {speedup:>7.2f}x  {out_vm.strip()}")


if __name__ == "__main__":
    main()
