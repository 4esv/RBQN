#!/usr/bin/env python3
"""Rewrite the README multicore and GPU tables from a bench/wow results file (#81, #146).

Usage: python3 -I bench/wow/readme_tables.py bench/wow/results/<file>.md
Copies the results file's multicore table between the <!-- multicore-table --> markers of
README.md, and its last table (sort, matmul, row sums) between the <!-- gpu-table --> markers
without the model and agreement columns. The sentences around the tables name the machine
and date; edit them by hand.
"""
import re, sys

res = open(sys.argv[1], encoding="utf-8").read().splitlines()


def table(prefix, agree):
    """Cells of the last table whose header starts with `prefix`; every row must agree."""
    start = max((i for i, l in enumerate(res) if l.startswith(prefix)), default=None)
    if start is None:
        sys.exit(f"{sys.argv[1]}: no table starting {prefix!r}")
    rows = []
    for l in res[start:]:
        if not l.startswith("|"):
            break
        rows.append([c.strip() for c in l.strip("|").split("|")])
    bad = [r[0] for r in rows if r[-1] not in ("yes", agree, "---")]
    if bad:
        sys.exit(f"{sys.argv[1]}: results do not agree for {', '.join(bad)}")
    return rows


def put(text, name, rows, cols):
    out = ["| " + " | ".join(r[:cols]) + " |" for r in rows]
    out[1] = "|" + "---|" * cols
    pat = rf"(<!-- {name} -->\n).*?(\n<!-- /{name} -->)"
    text, n = re.subn(pat, lambda m: m.group(1) + "\n".join(out) + m.group(2), text, flags=re.S)
    if n != 1:
        sys.exit(f"README.md: expected one <!-- {name} --> block, found {n}")
    return text


text = open("README.md", encoding="utf-8").read()
text = put(text, "multicore-table", table("| workload | CBQN | rbqn -t 1", "result agrees"), 6)
text = put(text, "gpu-table", table("| workload | CBQN | rbqn CPU", "rbqn modes agree"), 7)
open("README.md", "w", encoding="utf-8").write(text)
